//! Prints a digest of what a scan of this machine's fonts finds, and how long the scan took.
//!
//! The output has one sorted line per face, `path#index digest`. The digest covers the pattern the scan made
//! of the face (names, style, coverage, metadata) and the hash of the file. Two builds of the library that read
//! font files in different ways, mapped or only the needed ranges, must print the same lines.
//!
//! The first line is `# wall <ms> ms`: the time from the start of the scan to its end and, on Linux, the CPU
//! time the process used meanwhile. It is not part of the comparison.
//!
//! Run it with `cargo run --release --features "async-registry" --example scan_digest -- [--dir PATH]... [--threads N]`.

use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    path::PathBuf,
    time::{Duration, Instant},
};

use rust_fontconfig::{config::FcScanConfig, registry::FcFontRegistry};

/// Returns the CPU time this process has used so far, user and system, in milliseconds.
///
/// Reads `/proc/self/stat` (Linux), where a tick is 10 ms, and returns `None` if that file cannot be read.
fn cpu_ms() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // Take the fields after the command name, which is in parentheses and may contain spaces.
    // State is the first field, utime the 12th.
    let after = stat.rsplit_once(')')?.1;
    let fields: Vec<&str> = after.split_whitespace().collect();
    let (utime, stime): (u64, u64) = (fields.get(11)?.parse().ok()?, fields.get(12)?.parse().ok()?);
    Some((utime + stime) * 10)
}

fn main() {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut threads = 0usize;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dir" => dirs.push(PathBuf::from(args.next().expect("--dir wants a path"))),
            "--threads" => threads = args.next().expect("--threads wants a number").parse().expect("a number"),
            other => panic!("unknown option {other}"),
        }
    }
    let registry = if dirs.is_empty() {
        FcFontRegistry::new()
    } else {
        FcFontRegistry::new_with_config(FcScanConfig { font_dirs: dirs, priority_families: Vec::new() })
    };
    registry.set_persist_on_complete(false);
    registry.set_builder_threads(threads);
    let cpu_before = cpu_ms();
    let begun = Instant::now();
    registry.spawn_scout_and_builders();
    let deadline = Instant::now() + Duration::from_secs(900);
    while !registry.is_build_complete() {
        assert!(Instant::now() < deadline, "the scan did not finish");
        std::thread::sleep(Duration::from_micros(500));
    }
    let wall = begun.elapsed();
    let cpu = cpu_before.zip(cpu_ms()).map(|(before, after)| after.saturating_sub(before));

    let mut lines: Vec<String> = registry
        .cache
        .list()
        .into_iter()
        .filter_map(|(pattern, id)| {
            let font = registry.get_disk_font_path(&id)?;
            let mut hasher = DefaultHasher::new();
            format!("{pattern:?}").hash(&mut hasher);
            font.bytes_hash.hash(&mut hasher);
            Some(format!("{}#{} {:016x}", font.path, font.font_index, hasher.finish()))
        })
        .collect();
    lines.sort();
    match cpu {
        Some(cpu) => println!("# wall {:.1} ms, {} faces, cpu {cpu} ms", wall.as_secs_f64() * 1000.0, lines.len()),
        None => println!("# wall {:.1} ms, {} faces", wall.as_secs_f64() * 1000.0, lines.len()),
    }
    for line in lines {
        println!("{line}");
    }
}
