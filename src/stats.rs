//! Statistics about where a font scan spends its time.
//!
//! The scout and the builders of an [`crate::registry::FcFontRegistry`] add to the counters of
//! [`ScanCounters`] while they work. [`FcFontRegistry::scan_stats`] reads the counters into an
//! [`FcScanStats`], which prints as a table.
//!
//! - The counters hold nanoseconds, counts and bytes; [`FcScanStats`] reports times as `Duration`s.
//! - Each registry has its own counters; they are not global.
//!
//! [`FcFontRegistry::scan_stats`]: crate::registry::FcFontRegistry::scan_stats

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

/// A running clock. On targets without a clock (wasm) it reads 0.
#[derive(Clone, Copy)]
pub(crate) struct Stopwatch {
    #[cfg(not(target_family = "wasm"))]
    started: std::time::Instant,
}

impl Stopwatch {
    #[inline]
    pub(crate) fn start() -> Self {
        Self {
            #[cfg(not(target_family = "wasm"))]
            started: std::time::Instant::now(),
        }
    }

    /// Nanoseconds since [`Self::start`] (0 without a clock).
    #[inline]
    pub(crate) fn ns(&self) -> u64 {
        #[cfg(not(target_family = "wasm"))]
        {
            u64::try_from(self.started.elapsed().as_nanos()).unwrap_or(u64::MAX)
        }
        #[cfg(target_family = "wasm")]
        {
            0
        }
    }

    /// Returns the nanoseconds since [`Self::start`] and restarts the clock.
    #[inline]
    pub(crate) fn lap(&mut self) -> u64 {
        let ns = self.ns();
        *self = Self::start();
        ns
    }
}

/// Time the builders spent on one font file, by phase, in nanoseconds.
///
/// It is added to the registry's counters after the file.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ParseTimes {
    /// `File::open`, the reads of the file and, for a file the parser unpacks, its memory map.
    pub(crate) open_map: u64,
    /// The `head`, `post` and `OS/2` tables of every face.
    pub(crate) tables: u64,
    /// Reading the `cmap` table of every face for its exact coverage.
    pub(crate) cmap: u64,
    /// Monospace detection from the `OS/2` PANOSE bytes, falling back to the advances in `hmtx`.
    pub(crate) monospace: u64,
    /// Copying the `name` table and reading its strings.
    pub(crate) name: u64,
    /// Building the patterns of a face, including the clones of its coverage and strings and the
    /// set that drops duplicates.
    pub(crate) patterns: u64,
    /// The content hash of the file.
    pub(crate) hash: u64,
    /// Faces parsed.
    pub(crate) faces: u64,
    /// Bytes of the file.
    pub(crate) bytes: u64,
    /// Ranges of coverage of all the faces, before they are merged.
    pub(crate) ranges: u64,
    /// Reading the font file's header and table directories, before the first face.
    pub(crate) preamble: u64,
    /// The whole of `FcParseFontTimed`, including unmapping the file.
    pub(crate) whole: u64,
}

impl ParseTimes {
    pub(crate) fn add(&mut self, other: &Self) {
        self.open_map += other.open_map;
        self.tables += other.tables;
        self.cmap += other.cmap;
        self.monospace += other.monospace;
        self.name += other.name;
        self.patterns += other.patterns;
        self.hash += other.hash;
        self.faces += other.faces;
        self.bytes += other.bytes;
        self.ranges += other.ranges;
        self.preamble += other.preamble;
        self.whole += other.whole;
    }

    pub(crate) fn parse_total(&self) -> u64 {
        self.tables + self.cmap + self.monospace + self.name + self.patterns
    }
}

/// Timing of one font file. Recorded only after [`ScanCounters::set_record_files`] enabled it.
#[derive(Debug, Clone)]
pub struct FcFileTiming {
    /// The path of the file.
    pub path: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// Faces in the file (more than one in a collection).
    pub faces: u64,
    /// Ranges of coverage the faces hold together (a CJK face has thousands).
    pub ranges: u64,
    /// Time from opening the file to the end of the insertion, excluding the wait for a job.
    pub total: Duration,
    /// Part of `total` spent on `cmap` coverage.
    pub cmap: Duration,
    /// Part of `total` spent on the `name` table.
    pub name: Duration,
}

/// Counters that a registry's scout and builders add to.
///
/// Times are in nanoseconds, summed over all threads that did the work.
#[derive(Debug, Default)]
pub struct ScanCounters {
    // Scout.
    pub(crate) walk: AtomicU64,
    pub(crate) listed_files: AtomicU64,
    pub(crate) register: AtomicU64,
    // Builders.
    pub(crate) idle: AtomicU64,
    pub(crate) lock_wait: AtomicU64,
    pub(crate) parse: ParseCounters,
    pub(crate) insert: AtomicU64,
    pub(crate) files: AtomicU64,
    pub(crate) failed_files: AtomicU64,
    // Marks, in nanoseconds since the registry was made.
    pub(crate) scout_began: AtomicU64,
    pub(crate) scout_done: AtomicU64,
    pub(crate) first_claim: AtomicU64,
    pub(crate) build_done: AtomicU64,
    // Manifest.
    pub(crate) cache_read: AtomicU64,
    pub(crate) cache_decode: AtomicU64,
    pub(crate) cache_insert: AtomicU64,
    pub(crate) cache_bytes: AtomicU64,
    pub(crate) cache_entries: AtomicU64,
    pub(crate) cache_faces: AtomicU64,
    pub(crate) cache_collect: AtomicU64,
    pub(crate) cache_encode: AtomicU64,
    pub(crate) cache_write: AtomicU64,
    /// Whether the builders keep a record of every file ([`FcFileTiming`]).
    pub(crate) record_files: AtomicBool,
    pub(crate) file_records: Mutex<Vec<FcFileTiming>>,
}

/// [`ParseTimes`] as atomics.
#[derive(Debug, Default)]
pub(crate) struct ParseCounters {
    pub(crate) open_map: AtomicU64,
    pub(crate) tables: AtomicU64,
    pub(crate) cmap: AtomicU64,
    pub(crate) monospace: AtomicU64,
    pub(crate) name: AtomicU64,
    pub(crate) patterns: AtomicU64,
    pub(crate) hash: AtomicU64,
    pub(crate) faces: AtomicU64,
    pub(crate) bytes: AtomicU64,
    pub(crate) ranges: AtomicU64,
    pub(crate) preamble: AtomicU64,
    pub(crate) whole: AtomicU64,
}

impl ParseCounters {
    pub(crate) fn add(&self, t: &ParseTimes) {
        self.open_map.fetch_add(t.open_map, Relaxed);
        self.tables.fetch_add(t.tables, Relaxed);
        self.cmap.fetch_add(t.cmap, Relaxed);
        self.monospace.fetch_add(t.monospace, Relaxed);
        self.name.fetch_add(t.name, Relaxed);
        self.patterns.fetch_add(t.patterns, Relaxed);
        self.hash.fetch_add(t.hash, Relaxed);
        self.faces.fetch_add(t.faces, Relaxed);
        self.bytes.fetch_add(t.bytes, Relaxed);
        self.ranges.fetch_add(t.ranges, Relaxed);
        self.preamble.fetch_add(t.preamble, Relaxed);
        self.whole.fetch_add(t.whole, Relaxed);
    }
}

impl ScanCounters {
    /// Sets whether the builders keep a [`FcFileTiming`] for every file they parse from now on.
    pub fn set_record_files(&self, record: bool) {
        self.record_files.store(record, Relaxed);
    }

    pub(crate) fn recording(&self) -> bool {
        self.record_files.load(Relaxed)
    }

    pub(crate) fn record(&self, timing: FcFileTiming) {
        if let Ok(mut records) = self.file_records.lock() {
            records.push(timing);
        }
    }

    /// Removes and returns the per-file records made so far, slowest first.
    pub fn take_file_timings(&self) -> Vec<FcFileTiming> {
        let mut records = self
            .file_records
            .lock()
            .map(|mut records| core::mem::take(&mut *records))
            .unwrap_or_default();
        records.sort_by(|a, b| b.total.cmp(&a.total));
        records
    }

    /// Returns a copy of the counters as they stand.
    pub fn snapshot(&self) -> FcScanStats {
        let ns = |a: &AtomicU64| Duration::from_nanos(a.load(Relaxed));
        let n = |a: &AtomicU64| a.load(Relaxed);
        FcScanStats {
            walk: ns(&self.walk),
            listed_files: n(&self.listed_files),
            register: ns(&self.register),
            idle: ns(&self.idle),
            lock_wait: ns(&self.lock_wait),
            open_map: ns(&self.parse.open_map),
            tables: ns(&self.parse.tables),
            cmap: ns(&self.parse.cmap),
            monospace: ns(&self.parse.monospace),
            name: ns(&self.parse.name),
            patterns: ns(&self.parse.patterns),
            hash: ns(&self.parse.hash),
            insert: ns(&self.insert),
            preamble: ns(&self.parse.preamble),
            whole: ns(&self.parse.whole),
            files: n(&self.files),
            failed_files: n(&self.failed_files),
            faces: n(&self.parse.faces),
            bytes: n(&self.parse.bytes),
            ranges: n(&self.parse.ranges),
            scout_began: ns(&self.scout_began),
            scout_done: ns(&self.scout_done),
            first_claim: ns(&self.first_claim),
            build_done: ns(&self.build_done),
            cache_read: ns(&self.cache_read),
            cache_decode: ns(&self.cache_decode),
            cache_insert: ns(&self.cache_insert),
            cache_bytes: n(&self.cache_bytes),
            cache_entries: n(&self.cache_entries),
            cache_faces: n(&self.cache_faces),
            cache_collect: ns(&self.cache_collect),
            cache_encode: ns(&self.cache_encode),
            cache_write: ns(&self.cache_write),
        }
    }
}

/// Statistics of where a scan spent its time, as returned by [`FcFontRegistry::scan_stats`].
///
/// Times of the scout and of the builders are sums over all threads that did the work. The builders'
/// total can therefore reach the number of builders times the wall clock time (`build_done`).
///
/// [`FcFontRegistry::scan_stats`]: crate::registry::FcFontRegistry::scan_stats
#[derive(Debug, Clone, Default)]
pub struct FcScanStats {
    /// Time the scout spent walking the font directories, or listing the fonts through CoreText on iOS.
    pub walk: Duration,
    /// Number of font files the scout listed.
    pub listed_files: u64,
    /// Time the scout spent putting the files into the path map and the build queue.
    pub register: Duration,
    /// Time the builders spent waiting for a job.
    pub idle: Duration,
    /// Time the builders spent waiting for the queue's lock.
    pub lock_wait: Duration,
    /// Time spent opening files, reading them and, for files the parser unpacks, mapping them.
    pub open_map: Duration,
    /// Time spent on the `head`, `post` and `OS/2` tables.
    pub tables: Duration,
    /// Time spent on the `cmap` tables, which give the exact coverage.
    pub cmap: Duration,
    /// Time spent on monospace detection.
    pub monospace: Duration,
    /// Time spent on the `name` tables.
    pub name: Duration,
    /// Time spent building the patterns.
    pub patterns: Duration,
    /// Time spent on the content hash of the files.
    pub hash: Duration,
    /// Time spent putting the patterns into the cache, including the wait for its write lock.
    pub insert: Duration,
    /// Time spent reading the header and the table directories of a font file, before its first face.
    pub preamble: Duration,
    /// Total time spent parsing the files. What the phases above do not cover is the unmapping of
    /// the files and the time between phases.
    pub whole: Duration,
    /// Number of files parsed.
    pub files: u64,
    /// Number of files that did not parse.
    pub failed_files: u64,
    /// Number of faces parsed.
    pub faces: u64,
    /// Total size in bytes of the files parsed. A scan reads only part of the larger ones.
    pub bytes: u64,
    /// Number of coverage ranges of all the faces, before they are merged.
    pub ranges: u64,
    /// Time from the creation of the registry until the scout began.
    pub scout_began: Duration,
    /// Time from the creation of the registry until the scout had listed everything.
    pub scout_done: Duration,
    /// Time from the creation of the registry until the first builder began to parse a file.
    pub first_claim: Duration,
    /// Time from the creation of the registry until the last builder finished.
    pub build_done: Duration,
    /// Time spent reading the manifest from disk.
    pub cache_read: Duration,
    /// Time spent decoding the manifest.
    pub cache_decode: Duration,
    /// Time spent putting the manifest's faces into the cache.
    pub cache_insert: Duration,
    /// Size in bytes of the manifest read or written.
    pub cache_bytes: u64,
    /// Number of files in the manifest.
    pub cache_entries: u64,
    /// Number of faces in the manifest.
    pub cache_faces: u64,
    /// Time spent collecting the faces to write.
    pub cache_collect: Duration,
    /// Time spent encoding the manifest.
    pub cache_encode: Duration,
    /// Time spent writing the manifest (create, write, sync, rename).
    pub cache_write: Duration,
}

impl FcScanStats {
    /// Time the builders spent parsing the tables of a face, excluding opening, hashing and inserting.
    #[must_use]
    pub fn parse_total(&self) -> Duration {
        self.tables + self.cmap + self.monospace + self.name + self.patterns
    }

    /// Time the builders were busy, excluding the wait for a job.
    #[must_use]
    pub fn builders_busy(&self) -> Duration {
        self.open_map + self.parse_total() + self.hash + self.insert
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

impl fmt::Display for FcScanStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let busy = ms(self.builders_busy()).max(f64::MIN_POSITIVE);
        let pct = |d: Duration| ms(d) * 100.0 / busy;
        writeln!(
            f,
            "scout   began {:8.1} ms   listed {:8.1} ms   walk {:8.1} ms ({} files)   register {:8.1} ms",
            ms(self.scout_began),
            ms(self.scout_done),
            ms(self.walk),
            self.listed_files,
            ms(self.register)
        )?;
        writeln!(
            f,
            "builders began {:8.1} ms   done at {:8.1} ms   {} files ({} failed), {} faces, {:.1} MB of files, {} ranges of coverage",
            ms(self.first_claim),
            ms(self.build_done),
            self.files,
            self.failed_files,
            self.faces,
            self.bytes as f64 / 1_048_576.0,
            self.ranges
        )?;
        writeln!(
            f,
            "  idle {:8.1} ms   lock wait {:8.1} ms   busy {:8.1} ms (sum over builder threads)",
            ms(self.idle),
            ms(self.lock_wait),
            busy
        )?;
        for (name, d) in [
            ("open + map", self.open_map),
            ("head post OS/2", self.tables),
            ("cmap coverage", self.cmap),
            ("monospace", self.monospace),
            ("name table", self.name),
            ("make patterns", self.patterns),
            ("content hash", self.hash),
            ("insert into cache", self.insert),
        ] {
            writeln!(f, "    {name:<18} {:9.1} ms {:5.1} %", ms(d), pct(d))?;
        }
        let accounted = self.open_map + self.parse_total() + self.hash;
        writeln!(
            f,
            "    file header        {:9.1} ms        of the parse of the files: {:.1} ms in all, {:.1} ms in none of the phases",
            ms(self.preamble),
            ms(self.whole),
            ms(self.whole.saturating_sub(accounted + self.preamble))
        )?;
        if self.cache_bytes > 0 {
            writeln!(
                f,
                "manifest {} bytes, {} files, {} faces: read {:.1} ms, decode {:.1} ms, insert {:.1} ms | collect {:.1} ms, encode {:.1} ms, write {:.1} ms",
                self.cache_bytes,
                self.cache_entries,
                self.cache_faces,
                ms(self.cache_read),
                ms(self.cache_decode),
                ms(self.cache_insert),
                ms(self.cache_collect),
                ms(self.cache_encode),
                ms(self.cache_write)
            )?;
        }
        Ok(())
    }
}
