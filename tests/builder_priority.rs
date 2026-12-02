//! The builder threads of a scan can run at a lower scheduling priority than the app's own threads
//! (`FcFontRegistry::set_builder_low_priority`): a scan then takes the processor where the app leaves it. A scan at the lower
//! priority finds what a scan at the ordinary one finds.
//!
//!   cargo test --features cache,async-registry,parsing --test builder_priority

#![cfg(all(
    feature = "async-registry",
    feature = "parsing",
    not(feature = "single-thread-unsafe-locks")
))]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rust_fontconfig::config::FcScanConfig;
use rust_fontconfig::registry::FcFontRegistry;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures")
}

/// A scan of the fixtures: how many faces it found.
fn scan(low_priority: bool) -> usize {
    let registry = FcFontRegistry::new_with_config(FcScanConfig {
        font_dirs: vec![fixtures()],
        priority_families: Vec::new(),
    });
    registry.set_persist_on_complete(false);
    registry.set_builder_low_priority(low_priority);
    registry.spawn_scout_and_builders();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !registry.is_build_complete() {
        assert!(Instant::now() < deadline, "the scan did not complete");
        std::thread::sleep(Duration::from_millis(5));
    }
    registry.list().len()
}

/// The nice value in the `stat` file of a thread (Linux): the state is the first field after the name (which is in
/// parentheses), the nice value the 17th.
#[cfg(target_os = "linux")]
fn nice_in(stat_file: &Path) -> Option<i64> {
    let stat = std::fs::read_to_string(stat_file).ok()?;
    let after = stat.rsplit_once(')')?.1;
    after.split_whitespace().nth(16)?.parse().ok()
}

/// The nice values of the threads of this process whose name starts with `prefix` (`/proc/self/task/<tid>`).
#[cfg(target_os = "linux")]
fn nice_values(prefix: &str) -> Vec<i64> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc/self/task").expect("the tasks of this process").flatten() {
        let name = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        if name.trim().starts_with(prefix) {
            found.extend(nice_in(&entry.path().join("stat")));
        }
    }
    found
}

/// Builders of a lazy scout wait for jobs and stay: the test reads the nice values of two of them.
#[cfg(target_os = "linux")]
fn builders_nice(low_priority: bool) -> Vec<i64> {
    // Builders of an earlier registry of this process leave within 100 ms of its shutdown.
    let left = Instant::now() + Duration::from_secs(10);
    while !nice_values("rfc-font-build").is_empty() && Instant::now() < left {
        std::thread::sleep(Duration::from_millis(10));
    }
    let registry = FcFontRegistry::new_with_config(FcScanConfig {
        font_dirs: Vec::new(),
        priority_families: Vec::new(),
    });
    registry.set_persist_on_complete(false);
    registry.set_scout_lazy(true);
    registry.set_builder_threads(2);
    registry.set_builder_low_priority(low_priority);
    registry.spawn_scout_and_builders();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut nice = Vec::new();
    while Instant::now() < deadline {
        nice = nice_values("rfc-font-build");
        // Two builders, each with the priority it will keep (a thread sets it as its first step: wait for the change).
        if nice.len() == 2 && (!low_priority || nice.iter().all(|value| *value >= 10)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    registry.shutdown();
    nice
}

/// One test, run in order: the tests of a file run side by side, and the builders of another test carry the same thread names.
#[test]
fn builders_run_at_the_priority_they_are_asked_to_and_a_scan_finds_the_same_faces_at_either() {
    let ordinary = scan(false);
    assert!(ordinary > 0, "premise: the fixtures hold fonts");
    assert_eq!(scan(true), ordinary, "a scan at the lower priority finds what a scan at the ordinary one finds");

    #[cfg(target_os = "linux")]
    {
        let low = builders_nice(true);
        assert_eq!(low.len(), 2, "two builders: {low:?}");
        assert!(low.iter().all(|value| *value >= 10), "nice values of the builders asked for the lower priority: {low:?}");

        let ordinary = builders_nice(false);
        assert_eq!(ordinary.len(), 2, "two builders: {ordinary:?}");
        // The nice value of this thread: the one the builders were started from.
        let own = nice_in(Path::new("/proc/thread-self/stat")).expect("the nice value of this thread");
        assert!(ordinary.iter().all(|value| *value == own), "builders {ordinary:?}, parent {own}");
    }
}
