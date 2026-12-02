//! What the scout does with the font files it finds.

use super::*;

use std::time::{Duration, Instant};

use crate::config::FcScanConfig;

fn registry() -> std::sync::Arc<FcFontRegistry> {
    FcFontRegistry::new_with_config(FcScanConfig {
        font_dirs: Vec::new(),
        priority_families: Vec::new(),
    })
}

fn paths(count: usize) -> Vec<PathBuf> {
    (0..count)
        .map(|i| PathBuf::from(format!("/nowhere/Face{i}-Regular.ttf")))
        .collect()
}

/// A builder waits on the queue's condition variable for a job: files that are registered must wake it, not leave it asleep
/// until the scout has listed every directory (or its wait runs out).
#[test]
fn registering_files_wakes_a_builder_waiting_for_a_job() {
    let registry = registry();
    let waiter = {
        let registry = registry.clone();
        std::thread::spawn(move || {
            let queue = registry.build_queue.lock().expect("the queue");
            let started = Instant::now();
            let (queue, result) = registry
                .queue_condvar
                .wait_timeout_while(queue, Duration::from_secs(5), |queue| queue.is_empty())
                .expect("the wait");
            (queue.len(), result.timed_out(), started.elapsed())
        })
    };
    std::thread::sleep(Duration::from_millis(50)); // the waiter is inside its wait
    registry.register_listed(&paths(3), &[], false);
    let (jobs, timed_out, waited) = waiter.join().expect("the waiter");
    assert!(!timed_out, "the builder was not woken by the registration (waited {waited:?})");
    assert_eq!(jobs, 3, "a job for each file");
}

#[test]
fn registered_files_are_known_by_family_and_queued_unless_the_scout_is_lazy() {
    let registry = registry();
    let files = paths(5);
    registry.register_listed(&files, &[], false);
    assert_eq!(registry.build_queue.lock().expect("the queue").len(), 5);
    let known: usize = registry.known_paths.read().expect("the known paths").values().map(Vec::len).sum();
    assert_eq!(known, 5);
    assert_eq!(registry.scan_stats().listed_files, 5);

    let lazy = self::registry();
    lazy.register_listed(&files, &[], true);
    assert!(lazy.build_queue.lock().expect("the queue").is_empty(), "a lazy scout queues nothing");
    let known: usize = lazy.known_paths.read().expect("the known paths").values().map(Vec::len).sum();
    assert_eq!(known, 5, "but it knows the files");
}

#[test]
fn registering_in_batches_lists_each_file_once() {
    let registry = registry();
    let files = paths(70);
    for batch in files.chunks(SCOUT_BATCH) {
        registry.register_listed(batch, &[], false);
    }
    let queue = registry.build_queue.lock().expect("the queue");
    let mut queued: Vec<&PathBuf> = queue.iter().map(|job| &job.path).collect();
    queued.sort();
    queued.dedup();
    assert_eq!(queued.len(), 70);
    assert_eq!(registry.scan_stats().listed_files, 70);
}
