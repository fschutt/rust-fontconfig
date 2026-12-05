//! Profiles where the time of a font scan goes.
//!
//! Scans the fonts of this machine, or of the given directories, with the registry's statistics enabled
//! and prints:
//!
//! - the time the scout and the builders spent in each phase
//! - the slowest files
//! - the manifest the scan writes
//! - the cost of a start that finds the manifest: reading it, decoding it, putting its faces into the
//!   cache and checking every font file it names
//!
//! Run it with `cargo run --release --features "async-registry cache" --example scan_profile -- [options]`.
//!
//! Options:
//!
//! - `--threads N`: builder threads of a scan, default one fewer than the cores. Repeat to compare counts.
//! - `--dir PATH`: scan this directory instead of the system's. Repeat for more directories.
//! - `--repeat N`: scans per thread count, default 1. Only the first scan of a process sees cold files.
//! - `--top N`: number of slowest files to list, default 12.
//! - `--manifest PATH`: where the manifest is written and read back, default a file in the temp directory.
//! - `--low-priority`: the builder threads lower their scheduling priority (`set_builder_low_priority`).
//! - `--main-load MS`: the main thread computes for MS milliseconds while each scan runs and reports how long that took.
//!   This is what a scan costs the thread of the app's first frame.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};

use rust_fontconfig::{config::FcScanConfig, registry::FcFontRegistry, FcFileTiming};

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

struct Options {
    threads: Vec<usize>,
    dirs: Vec<PathBuf>,
    repeat: usize,
    top: usize,
    manifest: PathBuf,
    low_priority: bool,
    main_load: u64,
}

fn options() -> Options {
    let mut o = Options {
        threads: Vec::new(),
        dirs: Vec::new(),
        repeat: 1,
        top: 12,
        low_priority: false,
        main_load: 0,
        manifest: std::env::temp_dir().join(format!("scan-profile-{}.bin", std::process::id())),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| panic!("{arg} wants a value"));
        match arg.as_str() {
            "--threads" => o.threads.push(value().parse().expect("a number of threads")),
            "--dir" => o.dirs.push(PathBuf::from(value())),
            "--repeat" => o.repeat = value().parse().expect("a number"),
            "--top" => o.top = value().parse().expect("a number"),
            "--manifest" => o.manifest = PathBuf::from(value()),
            "--low-priority" => o.low_priority = true,
            "--main-load" => o.main_load = value().parse().expect("a number of milliseconds"),
            other => panic!("unknown option {other}"),
        }
    }
    if o.threads.is_empty() {
        o.threads.push(0);
    }
    o
}

fn registry(o: &Options) -> std::sync::Arc<FcFontRegistry> {
    let registry = if o.dirs.is_empty() {
        FcFontRegistry::new()
    } else {
        FcFontRegistry::new_with_config(FcScanConfig {
            font_dirs: o.dirs.clone(),
            priority_families: Vec::new(),
        })
    };
    registry.set_persist_on_complete(false);
    registry
}

/// Waits for the build to end and returns the wall time since `begun`.
fn wait_for_build(registry: &FcFontRegistry, begun: Instant) -> Duration {
    let deadline = Instant::now() + Duration::from_secs(600);
    while !registry.is_build_complete() {
        assert!(Instant::now() < deadline, "the scan did not finish in ten minutes");
        std::thread::sleep(Duration::from_micros(500));
    }
    begun.elapsed()
}

/// Computation for the main thread to do while a scan runs.
fn spin(iterations: u64) -> u64 {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for i in 0..iterations {
        x = x.rotate_left(5) ^ i.wrapping_mul(0x0100_0000_01B3);
    }
    std::hint::black_box(x)
}

/// Returns the iterations of [`spin`] that take a millisecond on this machine while nothing else runs.
fn iterations_per_ms() -> u64 {
    let n = 2_000_000u64;
    let best = (0..5)
        .map(|_| {
            let begun = Instant::now();
            spin(n);
            begun.elapsed()
        })
        .min()
        .expect("five runs");
    ((n as f64 / ms(best)) as u64).max(1)
}

fn bucket(bytes: u64) -> &'static str {
    match bytes {
        0..=49_999 => "< 50 KB",
        50_000..=199_999 => "50-200 KB",
        200_000..=999_999 => "0.2-1 MB",
        1_000_000..=4_999_999 => "1-5 MB",
        _ => ">= 5 MB",
    }
}

fn print_files(files: &[FcFileTiming], top: usize) {
    println!("  slowest files (build time of the file: open, parse, insert):");
    for file in files.iter().take(top) {
        let name = file.path.rsplit('/').next().unwrap_or(&file.path);
        println!(
            "    {:8.2} ms  cmap {:7.2}  name {:6.2}  {:>9} B  {:3} faces  {:6} ranges  {name}",
            ms(file.total),
            ms(file.cmap),
            ms(file.name),
            file.bytes,
            file.faces,
            file.ranges
        );
    }
    let mut by_size: BTreeMap<&str, (usize, u64, Duration)> = BTreeMap::new();
    for file in files {
        let slot = by_size.entry(bucket(file.bytes)).or_default();
        slot.0 += 1;
        slot.1 += file.faces;
        slot.2 += file.total;
    }
    println!("  by size of the file:");
    for (label, (count, faces, total)) in by_size {
        println!("    {label:<10} {count:5} files {faces:5} faces {:9.1} ms", ms(total));
    }
    let total: Duration = files.iter().map(|f| f.total).sum();
    let mut sorted: Vec<Duration> = files.iter().map(|f| f.total).collect();
    sorted.sort_unstable();
    if !sorted.is_empty() {
        println!(
            "  per file: median {:.3} ms, p90 {:.3} ms, p99 {:.3} ms, sum {:.1} ms",
            ms(sorted[sorted.len() / 2]),
            ms(sorted[sorted.len() * 9 / 10]),
            ms(sorted[sorted.len() * 99 / 100]),
            ms(total)
        );
    }
    let big_ranges: u64 = files.iter().filter(|f| f.ranges > 2_000).map(|f| f.faces).sum();
    println!("  faces with more than 2000 ranges of coverage: {big_ranges}");
}

fn main() {
    let o = options();
    let cores = std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get);
    println!(
        "== scan_profile: {} {}, {cores} cores, dirs: {}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        if o.dirs.is_empty() { "the system's".to_string() } else { format!("{:?}", o.dirs) }
    );

    let per_ms = if o.main_load > 0 { iterations_per_ms() } else { 0 };
    for &threads in &o.threads {
        for round in 0..o.repeat {
            let registry = registry(&o);
            registry.stats.set_record_files(true);
            registry.set_builder_threads(threads);
            registry.set_builder_low_priority(o.low_priority);
            let used = registry.builder_thread_count();
            let begun = Instant::now();
            registry.spawn_scout_and_builders();
            let work = (o.main_load > 0).then(|| {
                let started = Instant::now();
                for _ in 0..o.main_load {
                    spin(per_ms);
                }
                started.elapsed()
            });
            let wall = wait_for_build(&registry, begun);
            let stats = registry.scan_stats();
            println!();
            println!(
                "== scan, {used} builder threads, round {} of {}: wall {:.1} ms, {} faces in the cache",
                round + 1,
                o.repeat,
                ms(wall),
                registry.cache.list().len()
            );
            print!("{stats}");
            if let Some(took) = work {
                println!(
                    "  main thread: {} ms of computation took {:.1} ms while the scan ran ({:.2}x){}",
                    o.main_load,
                    ms(took),
                    ms(took) / o.main_load as f64,
                    if o.low_priority { ", builders at a lower priority" } else { "" }
                );
            }
            let busy = stats.builders_busy();
            println!(
                "  builders: busy {:.1} ms over {:.1} ms of wall = {:.2} cores used of {used}; scout {:.1} ms of the wall",
                ms(busy),
                ms(wall),
                ms(busy) / ms(wall).max(0.001),
                ms(stats.scout_done)
            );
            let files = registry.stats.take_file_timings();
            print_files(&files, o.top);

            if round + 1 == o.repeat && threads == *o.threads.last().expect("a thread count") {
                manifest_profile(&o, &registry);
            }
        }
    }
}

/// Writes the manifest of `scanned`, reads it back into a fresh registry, and looks at every file it names.
fn manifest_profile(o: &Options, scanned: &FcFontRegistry) {
    println!();
    let begun = Instant::now();
    let saved = scanned.save_to_disk_cache_at(&o.manifest);
    println!("== manifest: written {} in {:.1} ms", saved.is_some(), ms(begun.elapsed()));
    let save = scanned.scan_stats();
    println!(
        "  {} bytes, {} files, {} faces: collect {:.1} ms, encode {:.1} ms, write {:.1} ms",
        save.cache_bytes,
        save.cache_entries,
        save.cache_faces,
        ms(save.cache_collect),
        ms(save.cache_encode),
        ms(save.cache_write)
    );

    for pass in 1..=3 {
        let fresh = registry(o);
        let begun = Instant::now();
        let loaded = fresh.load_from_disk_cache_at(&o.manifest);
        let total = begun.elapsed();
        let load = fresh.scan_stats();
        println!(
            "== a start that finds the manifest, pass {pass}: loaded {} in {:.2} ms (read {:.2}, decode {:.2}, insert {:.2}); {} faces",
            loaded.is_some(),
            ms(total),
            ms(load.cache_read),
            ms(load.cache_decode),
            ms(load.cache_insert),
            fresh.cache.list().len()
        );
    }

    let mut paths: Vec<String> = scanned
        .cache
        .list()
        .into_iter()
        .filter_map(|(_, id)| scanned.get_disk_font_path(&id).map(|font| font.path))
        .collect();
    paths.sort();
    paths.dedup();
    for pass in 1..=3 {
        let begun = Instant::now();
        let mut found = 0usize;
        for path in &paths {
            if std::fs::metadata(path).is_ok() {
                found += 1;
            }
        }
        let total = begun.elapsed();
        println!(
            "== looking at the {} font files (one metadata call each), pass {pass}: {found} found, {:.2} ms, {:.1} us each",
            paths.len(),
            ms(total),
            total.as_secs_f64() * 1e6 / paths.len().max(1) as f64
        );
    }
    for pass in 1..=3 {
        let begun = Instant::now();
        let mut found = 0usize;
        for path in &paths {
            if std::fs::File::open(path).and_then(|file| file.metadata()).is_ok() {
                found += 1;
            }
        }
        let total = begun.elapsed();
        println!(
            "== looking at the {} font files (open, fstat, close: what an app's check of a manifest may do), pass {pass}: {found} found, {:.2} ms, {:.1} us each",
            paths.len(),
            ms(total),
            total.as_secs_f64() * 1e6 / paths.len().max(1) as f64
        );
    }
    resolve_profile(o);
    let _ = std::fs::remove_file(&o.manifest);
}

/// Measures what resolving the chain of a font stack costs, for the default scripts and for the Latin block alone.
///
/// - The first call on a cache a manifest was just loaded into builds the chain.
/// - The second call is answered from the memo.
///
/// The Latin-only case matches an app's first layout, which requests only the blocks its text uses.
fn resolve_profile(o: &Options) {
    use rust_fontconfig::{FcWeight, PatternMatch, UnicodeRange};
    let stacks: [&[&str]; 7] = [
        &["sans-serif"],
        &["serif"],
        &["monospace"],
        &["system-ui", "sans-serif"],
        &["Arial", "Helvetica", "sans-serif"],
        &["EB Garamond", "Georgia", "serif"],
        &["Segoe UI", "Roboto", "Noto Sans", "sans-serif"],
    ];
    let latin = [UnicodeRange { start: 0x20, end: 0x24F }];
    let hints: [(&str, Option<&[UnicodeRange]>); 2] = [("default scripts", None), ("latin", Some(&latin))];
    for (label, hint) in hints {
        for pass in 1..=2 {
            let fresh = registry(o);
            if fresh.load_from_disk_cache_at(&o.manifest).is_none() {
                println!("== resolving chains: the manifest did not load");
                return;
            }
            let mut first_total = Duration::ZERO;
            let mut memo_total = Duration::ZERO;
            let mut slowest = (Duration::ZERO, String::new(), 0usize);
            for stack in stacks {
                let families: Vec<String> = stack.iter().map(|f| (*f).to_string()).collect();
                let begun = Instant::now();
                let chain = fresh.cache.resolve_font_chain_with_scripts(
                    &families,
                    FcWeight::Normal,
                    PatternMatch::False,
                    PatternMatch::False,
                    hint,
                    &mut Vec::new(),
                );
                let first = begun.elapsed();
                let begun = Instant::now();
                let _ = fresh.cache.resolve_font_chain_with_scripts(
                    &families,
                    FcWeight::Normal,
                    PatternMatch::False,
                    PatternMatch::False,
                    hint,
                    &mut Vec::new(),
                );
                memo_total += begun.elapsed();
                first_total += first;
                let faces: usize = chain.css_fallbacks.iter().map(|g| g.fonts.len()).sum::<usize>()
                    + chain.unicode_fallbacks.iter().map(|g| g.fonts.len()).sum::<usize>();
                if first > slowest.0 {
                    slowest = (first, stack.join(", "), faces);
                }
            }
            println!(
                "== resolving {} chains over {} faces, {label}, pass {pass}: first calls {:.2} ms in all ({:.2} ms each), memo {:.3} ms in all; slowest {:.2} ms ({}: {} faces in the chain)",
                stacks.len(),
                fresh.cache.list().len(),
                ms(first_total),
                ms(first_total) / stacks.len() as f64,
                ms(memo_total),
                ms(slowest.0),
                slowest.1,
                slowest.2
            );
        }
    }
}
