//! Tests that a scan reads only the tables it needs of a font file and finds the same patterns as
//! parsing the file from memory.
//!
//! - A file of up to 256 KB is read whole, in one request.
//! - A larger file is read in ranges: the header, the table directory of each face, and of each face `head`,
//!   `OS/2`, the start of `post`, `name` and the best `cmap` subtable.
//! - A scan of a directory gives the same patterns as `FcParseFontPatterns` of the bytes of each file. This is
//!   tested for a single face, for a file past the limit (a font with 300 KB behind its last table) and for a
//!   collection with more than one face.
//!
//! Run with `cargo test --features cache,async-registry,parsing --test sparse_reads`.

#![cfg(all(
    feature = "async-registry",
    feature = "parsing",
    not(feature = "single-thread-unsafe-locks")
))]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rust_fontconfig::{config::FcScanConfig, registry::FcFontRegistry, FcFontCache, FcParseFontPatterns, FcPattern};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join(name))
        .unwrap_or_else(|e| panic!("the fixture {name}: {e}"))
}

/// Creates a directory of its own that holds `files`.
fn directory(tag: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rfc-sparse-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a directory");
    for (name, bytes) in files {
        std::fs::write(dir.join(name), bytes).expect("a font file");
    }
    dir
}

/// Scans `dir` and returns the pattern of every face with its file name and face index, and the scan statistics.
fn scan(dir: &Path) -> (Vec<(String, usize, FcPattern)>, rust_fontconfig::FcScanStats) {
    let registry = FcFontRegistry::new_with_config(FcScanConfig {
        font_dirs: vec![dir.to_path_buf()],
        priority_families: Vec::new(),
    });
    registry.set_persist_on_complete(false);
    registry.spawn_scout_and_builders();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !registry.is_build_complete() {
        assert!(Instant::now() < deadline, "the scan did not complete");
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut found: Vec<(String, usize, FcPattern)> = registry
        .cache
        .list()
        .into_iter()
        .filter_map(|(pattern, id)| {
            let font = registry.get_disk_font_path(&id)?;
            let name = Path::new(&font.path).file_name()?.to_string_lossy().into_owned();
            Some((name, font.font_index, pattern))
        })
        .collect();
    found.sort_by(|a, b| (&a.0, a.1, format!("{:?}", a.2)).cmp(&(&b.0, b.1, format!("{:?}", b.2))));
    (found, registry.scan_stats())
}

/// Parses `bytes` and returns the patterns, with the ranges merged as a cache holds them.
fn from_memory(bytes: &[u8]) -> Vec<FcPattern> {
    let mut patterns = FcParseFontPatterns(bytes).expect("the bytes parse");
    for pattern in &mut patterns {
        pattern.unicode_ranges = FcFontCache::normalize_unicode_ranges(std::mem::take(&mut pattern.unicode_ranges));
    }
    patterns
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Builds a collection of `faces` copies of the single-face font `font`.
///
/// The collection is the header followed by the copies, with the table offsets of each copy moved to where the
/// copy lies in the collection.
fn collection(font: &[u8], faces: usize) -> Vec<u8> {
    let num_tables = u16::from_be_bytes([font[4], font[5]]) as usize;
    let header = 12 + 4 * faces;
    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(faces as u32).to_be_bytes());
    let mut at = header;
    let mut starts = Vec::new();
    for _ in 0..faces {
        at = (at + 3) & !3;
        starts.push(at);
        at += font.len();
    }
    for start in &starts {
        out.extend_from_slice(&(*start as u32).to_be_bytes());
    }
    for start in starts {
        out.resize(start, 0);
        let mut copy = font.to_vec();
        for table in 0..num_tables {
            let record = 12 + 16 * table;
            let moved = be32(&copy, record + 8) + start as u32;
            copy[record + 8..record + 12].copy_from_slice(&moved.to_be_bytes());
        }
        out.extend_from_slice(&copy);
    }
    out
}

/// Builds a collection of `faces` faces that all use the tables of one font.
///
/// The collection holds the bytes of the font once, behind the collection's header, and an offset table for each
/// face: the font's own for the first face, copies of it behind the font for the others. The faces share every table.
fn shared_collection(font: &[u8], faces: usize) -> Vec<u8> {
    let num_tables = u16::from_be_bytes([font[4], font[5]]) as usize;
    let directory = 12 + 16 * num_tables;
    let start = (12 + 4 * faces + 3) & !3;
    let copies = (start + font.len() + 3) & !3;
    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(faces as u32).to_be_bytes());
    out.extend_from_slice(&(start as u32).to_be_bytes());
    for face in 1..faces {
        out.extend_from_slice(&((copies + (face - 1) * directory) as u32).to_be_bytes());
    }
    out.resize(start, 0);
    let mut moved = font.to_vec();
    for table in 0..num_tables {
        let record = 12 + 16 * table;
        let at = be32(&moved, record + 8) + start as u32;
        moved[record + 8..record + 12].copy_from_slice(&at.to_be_bytes());
    }
    out.extend_from_slice(&moved);
    out.resize(copies, 0);
    for _ in 1..faces {
        out.extend_from_slice(&moved[..directory]);
    }
    out
}

fn assert_same_patterns(name: &str, bytes: &[u8]) {
    let dir = directory(&name.replace('.', "-"), &[(name, bytes)]);
    let (found, stats) = scan(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(stats.failed_files, 0, "{name}: the file did not parse");
    assert_eq!(stats.files, 1, "{name}");
    assert_eq!(stats.bytes, bytes.len() as u64, "{name}: the size of the file");

    let expected = from_memory(bytes);
    assert!(!expected.is_empty(), "{name}: premise: the bytes parse");
    // Each face is found with the patterns the bytes give. The patterns are compared as sets because a
    // collection of copies holds each pattern once per copy.
    let mut found_patterns: Vec<String> = found.iter().map(|(_, _, p)| format!("{p:?}")).collect();
    found_patterns.sort();
    found_patterns.dedup();
    let mut expected_patterns: Vec<String> = expected.iter().map(|p| format!("{p:?}")).collect();
    expected_patterns.sort();
    expected_patterns.dedup();
    assert_eq!(found_patterns, expected_patterns, "{name}: the scan found other patterns than parsing the bytes");
}

#[test]
fn a_small_file_read_whole_gives_the_patterns_of_its_bytes() {
    for name in ["InstrumentSerif-Regular.ttf", "RedHatMono-VariableFont_wght.ttf", "Cantarell-VF.otf"] {
        let bytes = fixture(name);
        assert_same_patterns(name, &bytes);
    }
}

#[test]
fn a_file_past_the_limit_read_in_ranges_gives_the_patterns_of_its_bytes() {
    for name in ["InstrumentSerif-Regular.ttf", "RedHatMono-VariableFont_wght.ttf", "Cantarell-VF.otf"] {
        let mut bytes = fixture(name);
        // Append 300 KB after the last table. No table moves, and the file exceeds the limit for files read whole.
        bytes.resize(bytes.len() + 300 * 1024, 0);
        assert!(bytes.len() > 256 * 1024);
        assert_same_patterns(&format!("padded-{name}"), &bytes);
    }
}

#[test]
fn a_collection_gives_the_patterns_of_each_face() {
    for name in ["InstrumentSerif-Regular.ttf", "Cantarell-VF.otf"] {
        let font = fixture(name);
        let small = collection(&font, 3);
        assert_same_patterns(&format!("small-{name}.ttc"), &small);
        let mut padded = collection(&font, 3);
        padded.resize(padded.len() + 300 * 1024, 0);
        assert_same_patterns(&format!("padded-{name}.ttc"), &padded);
    }
}

#[test]
fn a_font_file_is_parsed_by_its_path_as_a_scan_parses_it() {
    let font = fixture("InstrumentSerif-Regular.ttf");
    let mut padded = font.clone();
    padded.resize(padded.len() + 300 * 1024, 0); // larger than the limit for files read whole
    let dir = directory("byfile", &[("one.ttf", &font), ("padded.ttf", &padded), ("notes.ttf", b"this is no font")]);
    for name in ["one.ttf", "padded.ttf"] {
        let path = dir.join(name);
        let parsed = rust_fontconfig::FcParseFontFile(&path).unwrap_or_else(|| panic!("{name} parses"));
        let mut found: Vec<String> = parsed.iter().map(|(pattern, _)| format!("{pattern:?}")).collect();
        let mut expected: Vec<String> = from_memory(&font).iter().map(|pattern| format!("{pattern:?}")).collect();
        found.sort();
        expected.sort();
        assert_eq!(found, expected, "{name}: the patterns of the bytes");
        for (_, at) in &parsed {
            assert_eq!(at.path, path.to_string_lossy(), "{name}: the file");
            assert_eq!(at.font_index, 0, "{name}: the face");
        }
    }
    assert!(rust_fontconfig::FcParseFontFile(&dir.join("notes.ttf")).is_none(), "a file that is no font");
    assert!(rust_fontconfig::FcParseFontFile(&dir.join("absent.ttf")).is_none(), "a file that is not there");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_collection_whose_faces_share_their_tables_gives_the_patterns_of_its_bytes() {
    for name in ["InstrumentSerif-Regular.ttf", "RedHatMono-VariableFont_wght.ttf"] {
        let font = fixture(name);
        let small = shared_collection(&font, 4);
        assert_same_patterns(&format!("shared-small-{name}.ttc"), &small);
        let mut padded = shared_collection(&font, 4);
        padded.resize(padded.len() + 300 * 1024, 0);
        assert_same_patterns(&format!("shared-padded-{name}.ttc"), &padded);
    }
}

#[test]
fn the_faces_of_a_collection_that_share_a_cmap_have_its_coverage_each() {
    let font = fixture("InstrumentSerif-Regular.ttf");
    let expected = from_memory(&font);
    let mut bytes = shared_collection(&font, 3);
    bytes.resize(bytes.len() + 300 * 1024, 0);
    let dir = directory("sharedfaces", &[("shared.ttc", &bytes)]);
    let (found, _) = scan(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(found.len(), 3 * expected.len(), "a pattern for each name of each face");
    for (_, _, pattern) in &found {
        assert!(!pattern.unicode_ranges.is_empty());
        assert_eq!(pattern.unicode_ranges, expected[0].unicode_ranges, "the coverage of the font each face shares");
    }
}

#[test]
fn a_collection_is_found_face_by_face() {
    let font = fixture("InstrumentSerif-Regular.ttf");
    let mut bytes = collection(&font, 3);
    bytes.resize(bytes.len() + 300 * 1024, 0);
    let dir = directory("faces", &[("three.ttc", &bytes)]);
    let (found, stats) = scan(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(stats.faces, 3, "the faces the scan parsed");
    let mut indices: Vec<usize> = found.iter().map(|(_, index, _)| *index).collect();
    indices.sort_unstable();
    indices.dedup();
    assert_eq!(indices, vec![0, 1, 2], "each face of the collection is a face of the cache");
}

#[test]
fn a_file_that_is_no_font_and_a_cut_font_do_not_stop_the_scan() {
    let font = fixture("InstrumentSerif-Regular.ttf");
    let cut = &font[..font.len() / 2];
    let mut padded_cut = cut.to_vec();
    padded_cut.resize(padded_cut.len() + 300 * 1024, 0);
    let dir = directory(
        "broken",
        &[
            ("good.ttf", &font),
            ("garbage.ttf", &[7u8; 5000]),
            ("empty.ttf", &[]),
            ("cut.ttf", cut),
            ("padded-cut.ttf", &padded_cut),
        ],
    );
    let (found, stats) = scan(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(found.iter().any(|(name, _, _)| name == "good.ttf"), "the good font is found");
    assert!(stats.failed_files >= 2, "the garbage and the empty file failed: {}", stats.failed_files);
}

#[test]
fn the_statistics_count_what_the_scan_read() {
    let bytes = fixture("RedHatMono-VariableFont_wght.ttf");
    let dir = directory("stats", &[("a.ttf", &bytes), ("b.ttf", &bytes)]);
    let (_, stats) = scan(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(stats.listed_files, 2);
    assert_eq!(stats.files, 2);
    assert_eq!(stats.faces, 2);
    assert_eq!(stats.bytes, 2 * bytes.len() as u64);
    assert!(stats.builders_busy() > Duration::ZERO);
    assert!(stats.build_done > Duration::ZERO, "the end of the build is marked");
}
