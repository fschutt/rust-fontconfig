//! Tests that the scout hands the files it finds to the builders in batches while it is still listing.
//!
//! A tree of more files than one batch is scanned whole, every file once, with one builder and with several.
//!
//! Run with `cargo test --features cache,async-registry,parsing --test scout_batches`.

#![cfg(all(
    feature = "async-registry",
    feature = "parsing",
    not(feature = "single-thread-unsafe-locks")
))]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rust_fontconfig::config::FcScanConfig;
use rust_fontconfig::registry::FcFontRegistry;

/// Creates a tree of `count` copies of a small font in four directories (the root, `a`, `a/b` and `c`).
/// Returns the root and the paths of the copies.
fn tree(tag: &str, count: usize) -> (PathBuf, Vec<PathBuf>) {
    let font = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/RedHatMono-VariableFont_wght.ttf"))
        .expect("a fixture font");
    let root = std::env::temp_dir().join(format!("rfc-batches-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dirs = [root.clone(), root.join("a"), root.join("a").join("b"), root.join("c")];
    for dir in &dirs {
        std::fs::create_dir_all(dir).expect("a directory");
    }
    let mut files = Vec::new();
    for i in 0..count {
        let path = dirs[i % dirs.len()].join(format!("Copy{i:03}.ttf"));
        std::fs::write(&path, &font).expect("a font file");
        files.push(path);
    }
    (root, files)
}

fn scan(root: &Path, threads: usize) -> std::sync::Arc<FcFontRegistry> {
    let registry = FcFontRegistry::new_with_config(FcScanConfig {
        font_dirs: vec![root.to_path_buf()],
        priority_families: Vec::new(),
    });
    registry.set_persist_on_complete(false);
    registry.set_builder_threads(threads);
    registry.spawn_scout_and_builders();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !registry.is_build_complete() {
        assert!(Instant::now() < deadline, "the scan with {threads} builders did not complete");
        std::thread::sleep(Duration::from_millis(5));
    }
    registry
}

#[test]
fn a_tree_of_more_files_than_one_batch_is_scanned_whole() {
    let (root, files) = tree("whole", 100);
    for threads in [1, 4] {
        let registry = scan(&root, threads);
        let stats = registry.scan_stats();
        assert_eq!(stats.listed_files, 100, "{threads} builders: the files the scout listed");
        assert_eq!(stats.files, 100, "{threads} builders: the files the builders parsed");
        assert_eq!(stats.failed_files, 0, "{threads} builders");
        let completed = registry.completed_paths.lock().expect("the completed paths");
        for file in &files {
            assert!(completed.contains(file), "{threads} builders: {} was not parsed", file.display());
        }
        assert_eq!(completed.len(), 100, "{threads} builders: each file once");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn files_that_are_no_fonts_are_not_listed() {
    let (root, _) = tree("others", 40);
    std::fs::write(root.join("notes.txt"), "not a font").expect("a file");
    std::fs::write(root.join("a").join("fonts.dir"), "0\n").expect("a file");
    let registry = scan(&root, 2);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(registry.scan_stats().listed_files, 40);
}
