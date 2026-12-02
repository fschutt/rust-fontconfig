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

#[test]
fn a_scan_at_a_lower_priority_finds_what_a_scan_at_the_ordinary_one_finds() {
    let ordinary = scan(false);
    assert!(ordinary > 0, "premise: the fixtures hold fonts");
    assert_eq!(scan(true), ordinary);
}

/// The nice values of the threads of this process whose name starts with `prefix` (Linux: `/proc/self/task/<tid>`).
#[cfg(target_os = "linux")]
fn nice_values(prefix: &str) -> Vec<i64> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc/self/task").expect("the tasks of this process").flatten() {
        let name = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        if !name.trim().starts_with(prefix) {
            continue;
        }
        let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        // The fields after the name (which is in parentheses): the state is the first, the nice value the 17th.
        let after = stat.rsplit_once(')').map(|(_, rest)| rest).unwrap_or_default();
        if let Some(nice) = after.split_whitespace().nth(16).and_then(|value| value.parse().ok()) {
            found.push(nice);
        }
    }
    found
}

/// Builders of a lazy scout wait for jobs and stay: the test reads the nice values of two of them.
#[cfg(target_os = "linux")]
fn builders_nice(low_priority: bool) -> Vec<i64> {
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

#[cfg(target_os = "linux")]
#[test]
fn builders_asked_to_run_at_a_lower_priority_have_a_higher_nice_value() {
    let low = builders_nice(true);
    assert_eq!(low.len(), 2, "two builders: {low:?}");
    assert!(low.iter().all(|value| *value >= 10), "nice values of the builders: {low:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn builders_keep_the_priority_of_their_parent_unless_asked() {
    let ordinary = builders_nice(false);
    assert_eq!(ordinary.len(), 2, "two builders: {ordinary:?}");
    // The nice value this test's own threads have (the threads the builders were started from).
    let own = nice_values("builder_priority").first().copied().unwrap_or(0);
    assert!(ordinary.iter().all(|value| *value == own), "builders {ordinary:?}, parent {own}");
}
