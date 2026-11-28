//! On-disk font cache serialization and deserialization.
//!
//! This entire module is gated on `feature = "cache"`.

use alloc::collections::btree_map::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use crate::registry::FcFontRegistry;
use crate::stats::Stopwatch;
use crate::{FcFontPath, FcPattern, FontId};

/// Font cache manifest for on-disk serialization.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FontManifest {
    /// Cache format version (bump on breaking changes)
    pub version: u32,
    /// Entries: path → cached font data
    pub entries: BTreeMap<String, FontCacheEntry>,
}

impl FontManifest {
    /// Cache format version. Bump on breaking changes.
    pub const CURRENT_VERSION: u32 = 4;
}

/// A single cached font file entry.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FontCacheEntry {
    /// File modification time (seconds since epoch)
    pub mtime_secs: u64,
    /// File size in bytes
    pub file_size: u64,
    /// 64-bit content hash of the whole file. 0 = not computed.
    #[serde(default)]
    pub bytes_hash: u64,
    /// Parsed font data for each font index in the file
    pub font_indices: Vec<FontIndexEntry>,
}

/// A single font face within a font file, for disk cache serialization.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FontIndexEntry {
    /// Parsed font metadata (name, family, weight, italic, unicode ranges, etc.)
    pub pattern: FcPattern,
    /// Zero-based index of this face within the font file (0 for single-face files)
    pub font_index: usize,
    /// Position in the file's `font_indices` of an earlier face that covers exactly the same characters, if there is one.
    ///
    /// `pattern.unicode_ranges` is empty then, and the coverage is that of the referenced face. The faces of a
    /// collection often share their `cmap` table and the coverage of a CJK font is thousands of ranges, so
    /// writing it once keeps the manifest small.
    pub ranges_of: Option<usize>,
}

/// Replaces the coverage of each face that equals the coverage of an earlier face with a reference to that face.
fn share_coverage(faces: &mut [FontIndexEntry]) {
    // The positions of the faces whose coverage is written out.
    let mut written: Vec<usize> = Vec::new();
    for at in 0..faces.len() {
        if faces[at].pattern.unicode_ranges.is_empty() {
            continue;
        }
        let same = written
            .iter()
            .copied()
            .find(|&first| faces[first].pattern.unicode_ranges == faces[at].pattern.unicode_ranges);
        match same {
            Some(first) => {
                faces[at].ranges_of = Some(first);
                faces[at].pattern.unicode_ranges = Vec::new();
            }
            None => written.push(at),
        }
    }
}

/// Inverts [`share_coverage`]: a face that refers to an earlier face takes its coverage.
///
/// A reference to a face that does not come before it, as in a damaged manifest, is ignored and the coverage stays empty.
fn expand_coverage(faces: &mut [FontIndexEntry]) {
    for at in 0..faces.len() {
        if let Some(first) = faces[at].ranges_of {
            if first < at {
                let ranges = faces[first].pattern.unicode_ranges.clone();
                faces[at].pattern.unicode_ranges = ranges;
            }
        }
    }
}

/// Counts what loading a manifest did with its entries.
///
/// An entry is loaded only if its font file still has the size and modification time the manifest recorded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheLoadReport {
    /// Faces added to the registry.
    pub loaded: usize,
    /// Entries whose file has a different size or modification time than recorded, for example after an OS
    /// update. They are not loaded, so the scan parses the file again.
    pub changed: usize,
    /// Entries whose file cannot be opened. They are not loaded.
    pub missing: usize,
}

impl CacheLoadReport {
    /// Whether no entry was changed or missing.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.changed == 0 && self.missing == 0
    }
}

impl FcFontRegistry {
    /// Load font metadata from the on-disk cache.
    #[cfg(not(target_family = "wasm"))]
    pub fn load_from_disk_cache(&self) -> Option<()> {
        self.load_from_disk_cache_at(&get_font_cache_path()?)
    }

    /// Load font metadata from the on-disk cache at a specific path.
    ///
    /// Each entry's font file is checked against the size and modification time the manifest recorded.
    ///
    /// - Returns `Some(())` if the manifest was read and every entry is current. The registry is then marked
    ///   as loaded from the cache, so a layout does not wait for the scan.
    /// - Returns `None` if there is no usable manifest (missing, truncated, damaged or of another format).
    /// - Returns `None` if some entry is stale. Current entries stay in the registry and are not parsed
    ///   again, stale ones are left to the scan, and a layout waits for it as it does without a cache.
    ///
    /// [`Self::load_from_disk_cache_checked_at`] returns the counts.
    #[cfg(not(target_family = "wasm"))]
    pub fn load_from_disk_cache_at(&self, cache_path: &std::path::Path) -> Option<()> {
        self.load_from_disk_cache_checked_at(cache_path)?
            .is_complete()
            .then_some(())
    }

    /// Like [`Self::load_from_disk_cache_at`], but returns the counts of loaded, changed and missing entries.
    ///
    /// Returns `None` if there is no usable manifest. Each entry's file is opened once without holding a
    /// lock, and its size and modification time are compared with the manifest's.
    #[cfg(not(target_family = "wasm"))]
    pub fn load_from_disk_cache_checked_at(
        &self,
        cache_path: &std::path::Path,
    ) -> Option<CacheLoadReport> {
        use std::io::Read;
        let mut watch = Stopwatch::start();
        let mut file = std::fs::File::open(cache_path).ok()?;
        let mut data = Vec::new();
        file.read_to_end(&mut data).ok()?;
        self.stats.cache_read.fetch_add(watch.lap(), Ordering::Relaxed);
        self.stats.cache_bytes.store(data.len() as u64, Ordering::Relaxed);
        let manifest: FontManifest = bincode::deserialize(&data).ok()?;
        self.stats.cache_decode.fetch_add(watch.lap(), Ordering::Relaxed);

        if manifest.version != FontManifest::CURRENT_VERSION {
            return None;
        }

        // Check the files first, without holding a lock; a manifest lists hundreds of them.
        let entries_total = manifest.entries.len() as u64;
        let faces_total: u64 = manifest.entries.values().map(|e| e.font_indices.len() as u64).sum();
        let mut report = CacheLoadReport::default();
        let good: Vec<(String, FontCacheEntry)> = manifest
            .entries
            .into_iter()
            .filter(|(path_str, entry)| match get_file_metadata(path_str) {
                None => {
                    report.missing += 1;
                    false
                }
                Some((mtime_secs, file_size))
                    if mtime_secs != entry.mtime_secs || file_size != entry.file_size =>
                {
                    report.changed += 1;
                    false
                }
                Some(_) => true,
            })
            .collect();

        let mut state = self.cache.state_write();
        let mut processed = self.processed_paths.lock().ok()?;
        let mut completed = self.completed_paths.lock().ok()?;
        self.stats.cache_entries.store(entries_total, Ordering::Relaxed);
        self.stats.cache_faces.store(faces_total, Ordering::Relaxed);

        // Consume the entries so that their patterns move into the cache without a second clone.
        for (path_str, entry) in good {
            let pb = PathBuf::from(&path_str);
            processed.insert(pb.clone());
            completed.insert(pb);
            let bytes_hash = entry.bytes_hash;
            let mut faces = entry.font_indices;
            expand_coverage(&mut faces);
            for idx_entry in faces {
                state.insert_disk_font(
                    idx_entry.pattern,
                    FontId::new(),
                    FcFontPath {
                        path: path_str.clone(),
                        font_index: idx_entry.font_index,
                        bytes_hash,
                    },
                );
                report.loaded += 1;
            }
        }

        drop(state);
        self.stats.cache_insert.fetch_add(watch.lap(), Ordering::Relaxed);
        if report.is_complete() {
            self.cache_loaded.store(true, Ordering::Release);
        }

        Some(report)
    }

    /// No-op on WASM — no filesystem access available.
    #[cfg(target_family = "wasm")]
    pub fn load_from_disk_cache(&self) -> Option<()> {
        None
    }

    /// No-op on WASM — no filesystem access available.
    #[cfg(target_family = "wasm")]
    pub fn load_from_disk_cache_at(&self, _cache_path: &std::path::Path) -> Option<()> {
        None
    }

    /// No-op on WASM — no filesystem access available.
    #[cfg(target_family = "wasm")]
    pub fn load_from_disk_cache_checked_at(
        &self,
        _cache_path: &std::path::Path,
    ) -> Option<CacheLoadReport> {
        None
    }

    /// Serialize the current registry state to the on-disk font cache.
    #[cfg(not(target_family = "wasm"))]
    pub fn save_to_disk_cache(&self) -> Option<()> {
        self.save_to_disk_cache_at(&get_font_cache_path()?)
    }

    /// Serialize the current registry state to the on-disk font cache at a specific path.
    #[cfg(not(target_family = "wasm"))]
    pub fn save_to_disk_cache_at(&self, cache_path: &std::path::Path) -> Option<()> {
        std::fs::create_dir_all(cache_path.parent()?).ok()?;

        let mut watch = Stopwatch::start();
        let state = self.cache.state_read();

        let mut entries: BTreeMap<String, FontCacheEntry> = BTreeMap::new();

        state
            .disk_fonts
            .iter()
            .filter_map(|(id, font_path)| {
                state.metadata.get(id).map(|pattern| (font_path, pattern))
            })
            .for_each(|(font_path, pattern)| {
                entries
                    .entry(font_path.path.clone())
                    .or_insert_with(|| {
                        let (mtime_secs, file_size) =
                            get_file_metadata(&font_path.path).unwrap_or((0, 0));
                        FontCacheEntry {
                            mtime_secs,
                            file_size,
                            bytes_hash: font_path.bytes_hash,
                            font_indices: Vec::new(),
                        }
                    })
                    .font_indices
                    .push(FontIndexEntry {
                        pattern: pattern.clone(),
                        font_index: font_path.font_index,
                        ranges_of: None,
                    });
            });
        for entry in entries.values_mut() {
            share_coverage(&mut entry.font_indices);
        }

        let manifest = FontManifest {
            version: FontManifest::CURRENT_VERSION,
            entries,
        };

        // Drop the lock before touching the filesystem to avoid stalling readers/writers.
        drop(state);
        self.stats.cache_collect.fetch_add(watch.lap(), Ordering::Relaxed);
        self.stats.cache_entries.store(manifest.entries.len() as u64, Ordering::Relaxed);
        self.stats.cache_faces.store(
            manifest.entries.values().map(|e| e.font_indices.len() as u64).sum(),
            Ordering::Relaxed,
        );

        let data = bincode::serialize(&manifest).ok()?;
        self.stats.cache_encode.fetch_add(watch.lap(), Ordering::Relaxed);
        self.stats.cache_bytes.store(data.len() as u64, Ordering::Relaxed);

        let mut tmp_name = cache_path.file_name()?.to_os_string();
        tmp_name.push(alloc::format!(".tmp-{}", std::process::id()));
        let tmp_path = cache_path.with_file_name(tmp_name);

        use std::io::Write;
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
        {
            Ok(f) => f,
            Err(_) => return None,
        };

        if file.write_all(&data).is_err() || file.sync_all().is_err() {
            drop(file);
            let _ = std::fs::remove_file(&tmp_path);
            return None;
        }
        drop(file);

        if std::fs::rename(&tmp_path, cache_path).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
            return None;
        }
        self.stats.cache_write.fetch_add(watch.lap(), Ordering::Relaxed);

        Some(())
    }

    /// No-op on WASM — no filesystem access available.
    #[cfg(target_family = "wasm")]
    pub fn save_to_disk_cache(&self) -> Option<()> {
        None
    }

    /// No-op on WASM — no filesystem access available.
    #[cfg(target_family = "wasm")]
    pub fn save_to_disk_cache_at(&self, _cache_path: &std::path::Path) -> Option<()> {
        None
    }
}

/// Get file mtime (seconds since epoch) and size in bytes.
pub fn get_file_metadata(path: &str) -> Option<(u64, u64)> {
    let meta = std::fs::File::open(path).and_then(|f| f.metadata()).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some((mtime, meta.len()))
}

/// Get the path to the font cache manifest file.
pub fn get_font_cache_path() -> Option<PathBuf> {
    let base = get_cache_base_dir()?;
    Some(base.join("fonts").join("manifest.bin"))
}

/// Get the base cache directory for rust-fontconfig.
#[cfg(not(target_family = "wasm"))]
pub fn get_cache_base_dir() -> Option<PathBuf> {
    dirs::cache_dir().map(|d| d.join("rfc"))
}

/// Returns `None` on platforms without a conventional cache directory (e.g. WASM).
#[cfg(target_family = "wasm")]
pub fn get_cache_base_dir() -> Option<PathBuf> {
    None
}

#[cfg(test)]
#[path = "disk_cache_test.rs"]
mod disk_cache_test;
