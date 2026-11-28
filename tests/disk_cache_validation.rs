//! Tests that `load_from_disk_cache_at` checks every manifest entry against its font file.
//!
//! An entry is loaded only if its file still has the size and modification time the manifest recorded.
//! The tests build manifests by hand over files that need not be fonts, and cover each way a file can
//! differ:
//!
//! - a changed size
//! - a changed modification time
//! - a missing file
//!
//! Current entries are loaded and not parsed again; stale entries are left to the scan. `cache_loaded`,
//! which lets a layout skip waiting for the scan, is set only if no entry was stale.
//!
//! Run with `cargo test --features cache --test disk_cache_validation`.

#![cfg(all(feature = "cache", not(target_family = "wasm")))]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rust_fontconfig::config::FcScanConfig;
use rust_fontconfig::disk_cache::{get_file_metadata, FontCacheEntry, FontIndexEntry, FontManifest};
use rust_fontconfig::registry::FcFontRegistry;
use rust_fontconfig::FcPattern;

/// A unique, self-cleaning scratch directory.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "rfc-validation-test-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
    fn manifest(&self) -> PathBuf {
        self.0.join("manifest.bin")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Creates a registry with no font directories that does not persist a manifest of its own.
fn registry() -> Arc<FcFontRegistry> {
    let registry = FcFontRegistry::new_with_config(FcScanConfig {
        font_dirs: Vec::new(),
        priority_families: Vec::new(),
    });
    registry.set_persist_on_complete(false);
    registry
}

/// Returns the manifest entry a save would write for the file at `path` right now.
fn entry_of(path: &Path, family: &str) -> FontCacheEntry {
    let (mtime_secs, file_size) =
        get_file_metadata(path.to_str().unwrap()).expect("the test file exists");
    FontCacheEntry {
        mtime_secs,
        file_size,
        bytes_hash: 0,
        font_indices: vec![FontIndexEntry {
            pattern: FcPattern {
                name: Some(family.to_string()),
                family: Some(family.to_string()),
                ..FcPattern::default()
            },
            font_index: 0,
            ranges_of: None,
        }],
    }
}

fn write_manifest(path: &Path, version: u32, files: &[(&Path, &str)]) {
    let entries: BTreeMap<String, FontCacheEntry> = files
        .iter()
        .map(|(file, family)| (file.to_str().unwrap().to_string(), entry_of(file, family)))
        .collect();
    let bytes = bincode::serialize(&FontManifest { version, entries }).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Creates three files and a manifest that lists them.
fn three(dir: &TempDir) -> [PathBuf; 3] {
    let files = [
        dir.file("A.ttf", &[1u8; 100]),
        dir.file("B.ttf", &[2u8; 200]),
        dir.file("C.ttf", &[3u8; 300]),
    ];
    write_manifest(
        &dir.manifest(),
        FontManifest::CURRENT_VERSION,
        &[(&files[0], "Alpha"), (&files[1], "Beta"), (&files[2], "Gamma")],
    );
    files
}

fn processed(registry: &FcFontRegistry, path: &Path) -> bool {
    registry.processed_paths.lock().unwrap().contains(path)
}

#[test]
fn a_manifest_whose_files_are_as_recorded_loads_whole() {
    let dir = TempDir::new("whole");
    let files = three(&dir);

    let a = registry();
    let report = a
        .load_from_disk_cache_checked_at(&dir.manifest())
        .expect("a readable manifest");
    assert_eq!((report.loaded, report.changed, report.missing), (3, 0, 0));
    assert!(report.is_complete());
    assert!(a.is_cache_loaded(), "a whole manifest is a loaded cache");
    assert_eq!(a.list().len(), 3);
    for file in &files {
        assert!(processed(&a, file), "{file:?} would be parsed again");
    }

    // `load_from_disk_cache_at` gives the same answer.
    let b = registry();
    assert_eq!(b.load_from_disk_cache_at(&dir.manifest()), Some(()));
    assert!(b.is_cache_loaded());
}

#[test]
fn a_file_of_another_size_is_left_to_the_scan() {
    let dir = TempDir::new("size");
    let files = three(&dir);
    // Replace the file with another of a different size, as an OS update does.
    std::fs::write(&files[1], [9u8; 250]).unwrap();

    let a = registry();
    let report = a.load_from_disk_cache_checked_at(&dir.manifest()).unwrap();
    assert_eq!((report.loaded, report.changed, report.missing), (2, 1, 0));
    assert!(!report.is_complete());
    assert!(
        !a.is_cache_loaded(),
        "a layout must wait for the scan that parses the changed file"
    );
    assert_eq!(a.list().len(), 2, "the stale entry's face is not in the registry");
    assert!(processed(&a, &files[0]) && processed(&a, &files[2]));
    assert!(
        !processed(&a, &files[1]),
        "the changed file is not marked as parsed: the scan parses it"
    );

    let b = registry();
    assert_eq!(b.load_from_disk_cache_at(&dir.manifest()), None);
    assert!(!b.is_cache_loaded());
    assert_eq!(b.list().len(), 2, "what is still good stays");
}

#[test]
fn a_file_with_another_time_is_left_to_the_scan() {
    let dir = TempDir::new("time");
    let files = three(&dir);
    // Same size, modification time one hour later.
    let later = SystemTime::now() + Duration::from_secs(3600);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&files[0])
        .unwrap()
        .set_modified(later)
        .unwrap();

    let a = registry();
    let report = a.load_from_disk_cache_checked_at(&dir.manifest()).unwrap();
    assert_eq!((report.loaded, report.changed, report.missing), (2, 1, 0));
    assert!(!a.is_cache_loaded());
    assert!(!processed(&a, &files[0]));
}

#[test]
fn a_file_that_is_gone_is_left_out() {
    let dir = TempDir::new("gone");
    let files = three(&dir);
    std::fs::remove_file(&files[2]).unwrap();

    let a = registry();
    let report = a.load_from_disk_cache_checked_at(&dir.manifest()).unwrap();
    assert_eq!((report.loaded, report.changed, report.missing), (2, 0, 1));
    assert!(!a.is_cache_loaded());
    assert_eq!(a.list().len(), 2);
    assert!(!processed(&a, &files[2]));
}

#[test]
fn a_manifest_of_another_format_or_a_cut_one_loads_nothing() {
    let dir = TempDir::new("format");
    let files = three(&dir);
    let good = std::fs::read(dir.manifest()).unwrap();

    // A different format version.
    write_manifest(
        &dir.manifest(),
        FontManifest::CURRENT_VERSION + 1,
        &[(&files[0], "Alpha")],
    );
    let a = registry();
    assert!(a.load_from_disk_cache_checked_at(&dir.manifest()).is_none());
    assert_eq!(a.load_from_disk_cache_at(&dir.manifest()), None);
    assert!(a.list().is_empty() && !a.is_cache_loaded());

    // Truncated at half its length, at 3 bytes and at 0 bytes.
    for cut in [good.len() / 2, 3, 0] {
        std::fs::write(dir.manifest(), &good[..cut]).unwrap();
        let b = registry();
        assert!(
            b.load_from_disk_cache_checked_at(&dir.manifest()).is_none(),
            "cut at {cut} of {}",
            good.len()
        );
        assert!(b.list().is_empty() && !b.is_cache_loaded());
    }

    // A manifest path that does not exist.
    let c = registry();
    assert!(c.load_from_disk_cache_checked_at(&dir.0.join("none.bin")).is_none());
}
