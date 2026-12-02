//! Where a font scan spends its time.
//!
//! The scout and the builders of an [`crate::registry::FcFontRegistry`] add to the counters of
//! [`ScanCounters`] while they work (nanoseconds, counts, bytes); [`FcFontRegistry::scan_stats`]
//! reads them into an [`FcScanStats`], which prints as a table. The counters are part of the
//! registry, not global: two registries count apart.
//!
//! [`FcFontRegistry::scan_stats`]: crate::registry::FcFontRegistry::scan_stats

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

/// A running clock that is a no-op on targets that have none (wasm).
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

    /// Nanoseconds since [`Self::start`], and the clock started again.
    #[inline]
    pub(crate) fn lap(&mut self) -> u64 {
        let ns = self.ns();
        *self = Self::start();
        ns
    }
}

/// What the builders spent on one font file, by phase (nanoseconds); added up into the registry's
/// counters after the file.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct ParseTimes {
    /// `File::open` and the first read of the file (the mapping of a file the parser unpacks).
    pub(crate) open_map: u64,
    /// The `head`, `post` and `OS/2` tables of every face.
    pub(crate) tables: u64,
    /// The `cmap` table: the exact coverage of every face.
    pub(crate) cmap: u64,
    /// The monospace detection (`OS/2` PANOSE, else the advances of `hmtx`).
    pub(crate) monospace: u64,
    /// The `name` table: copying it and reading its strings.
    pub(crate) name: u64,
    /// Making the patterns of a face (clones of its coverage and strings, the set that drops
    /// duplicates).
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
    /// The whole of `FcParseFontTimed`, the unmapping of the file included.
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

/// One font file as the builders met it (only recorded when asked: [`ScanCounters::record_files`]).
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
    /// Time from the open to the end of the insertion, without waiting for a job.
    pub total: Duration,
    /// Of which `cmap` coverage.
    pub cmap: Duration,
    /// Of which the `name` table.
    pub name: Duration,
}

/// The counters a registry's scout and builders add to. All times are nanoseconds, summed over
/// every thread that did the work.
#[derive(Debug, Default)]
pub struct ScanCounters {
    // ── the scout ──
    pub(crate) walk: AtomicU64,
    pub(crate) listed_files: AtomicU64,
    pub(crate) register: AtomicU64,
    // ── the builders ──
    pub(crate) idle: AtomicU64,
    pub(crate) lock_wait: AtomicU64,
    pub(crate) parse: ParseCounters,
    pub(crate) insert: AtomicU64,
    pub(crate) files: AtomicU64,
    pub(crate) failed_files: AtomicU64,
    // ── marks, nanoseconds after the scout began ──
    pub(crate) scout_began: AtomicU64,
    pub(crate) scout_done: AtomicU64,
    pub(crate) first_claim: AtomicU64,
    pub(crate) build_done: AtomicU64,
    // ── the manifest ──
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
    /// Keep a [`FcFileTiming`] for every file the builders parse from now on.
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

    /// Takes the per-file records made so far, slowest first.
    pub fn take_file_timings(&self) -> Vec<FcFileTiming> {
        let mut records = self
            .file_records
            .lock()
            .map(|mut records| core::mem::take(&mut *records))
            .unwrap_or_default();
        records.sort_by(|a, b| b.total.cmp(&a.total));
        records
    }

    /// The counters as they stand.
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

/// Where a scan spent its time: [`FcFontRegistry::scan_stats`].
///
/// The times of the scout and of the builders are sums over the threads that did the work, so
/// the builders' total can exceed the wall clock (`build_done`) by up to their number.
///
/// [`FcFontRegistry::scan_stats`]: crate::registry::FcFontRegistry::scan_stats
#[derive(Debug, Clone, Default)]
pub struct FcScanStats {
    /// The scout walking the font directories (or CoreText listing the fonts on iOS).
    pub walk: Duration,
    /// Font files the scout listed.
    pub listed_files: u64,
    /// The scout putting them into the path map and the build queue.
    pub register: Duration,
    /// Builders waiting for a job.
    pub idle: Duration,
    /// Builders waiting for the queue's lock.
    pub lock_wait: Duration,
    /// Opening a file and mapping it.
    pub open_map: Duration,
    /// `head`, `post` and `OS/2`.
    pub tables: Duration,
    /// `cmap`: the exact coverage.
    pub cmap: Duration,
    /// Monospace detection.
    pub monospace: Duration,
    /// The `name` table.
    pub name: Duration,
    /// Making the patterns.
    pub patterns: Duration,
    /// The content hash of a file.
    pub hash: Duration,
    /// Putting the patterns into the cache (the write lock included).
    pub insert: Duration,
    /// Reading the header and the table directories of a font file, before its first face.
    pub preamble: Duration,
    /// The whole of parsing the files: what the phases above do not account for is the unmapping of the
    /// files, the header and what is between.
    pub whole: Duration,
    /// Files parsed.
    pub files: u64,
    /// Files that did not parse.
    pub failed_files: u64,
    /// Faces parsed.
    pub faces: u64,
    /// Bytes of the files parsed: their sizes, a scan reads only part of the bigger ones.
    pub bytes: u64,
    /// Ranges of coverage of all the faces, before they are merged.
    pub ranges: u64,
    /// When the scout began, after the registry was made.
    pub scout_began: Duration,
    /// When the scout had listed everything.
    pub scout_done: Duration,
    /// When the first builder began to parse a file.
    pub first_claim: Duration,
    /// When the last builder finished.
    pub build_done: Duration,
    /// Reading the manifest from the disk.
    pub cache_read: Duration,
    /// Decoding it.
    pub cache_decode: Duration,
    /// Putting its faces into the cache.
    pub cache_insert: Duration,
    /// The size of the manifest read or written.
    pub cache_bytes: u64,
    /// Files in the manifest.
    pub cache_entries: u64,
    /// Faces in the manifest.
    pub cache_faces: u64,
    /// Collecting the faces to write.
    pub cache_collect: Duration,
    /// Encoding the manifest.
    pub cache_encode: Duration,
    /// Writing it (create, write, sync, rename).
    pub cache_write: Duration,
}

impl FcScanStats {
    /// The builders' time in parsing: the tables of a face, without opening, hashing and inserting.
    #[must_use]
    pub fn parse_total(&self) -> Duration {
        self.tables + self.cmap + self.monospace + self.name + self.patterns
    }

    /// Everything the builders did, waiting for a job excluded.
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
