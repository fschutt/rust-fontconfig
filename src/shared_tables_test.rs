//! Tests that the coverage of a `cmap` table is worked out once for the faces of a file that share it.

use super::*;

use std::{borrow::Cow, cell::Cell};

use allsorts::{error::ParseError, tables::FontTableProvider};

/// Builds a `cmap` subtable of format 12 from `groups` of `(first code, last code, first glyph)`.
fn format12(groups: &[(u32, u32, u32)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&12u16.to_be_bytes());
    bytes.extend_from_slice(&0u16.to_be_bytes());
    bytes.extend_from_slice(&((16 + 12 * groups.len()) as u32).to_be_bytes());
    bytes.extend_from_slice(&0u32.to_be_bytes());
    bytes.extend_from_slice(&(groups.len() as u32).to_be_bytes());
    for &(first, last, glyph) in groups {
        bytes.extend_from_slice(&first.to_be_bytes());
        bytes.extend_from_slice(&last.to_be_bytes());
        bytes.extend_from_slice(&glyph.to_be_bytes());
    }
    bytes
}

/// A face that counts how often its `cmap` is read.
struct Face<'a> {
    identity: Option<(u64, u64)>,
    subtable: Vec<u8>,
    reads: &'a Cell<usize>,
}

impl FontTableProvider for Face<'_> {
    fn table_data(&self, _tag: u32) -> Result<Option<Cow<'_, [u8]>>, ParseError> {
        Ok(None)
    }
    fn has_table(&self, _tag: u32) -> bool {
        false
    }
    fn table_tags(&self) -> Option<Vec<u32>> {
        None
    }
}

impl FaceTables for Face<'_> {
    fn table_prefix(&self, _tag: u32, _max: usize) -> Option<Cow<'_, [u8]>> {
        None
    }
    fn cmap_best_subtable(&self) -> Option<Cow<'_, [u8]>> {
        self.reads.set(self.reads.get() + 1);
        Some(Cow::Borrowed(&self.subtable))
    }
    fn cmap_identity(&self) -> Option<(u64, u64)> {
        self.identity
    }
}

fn latin() -> Vec<u8> {
    format12(&[(0x41, 0x5A, 1), (0x100, 0x17F, 30)])
}

fn latin_ranges() -> Vec<UnicodeRange> {
    vec![UnicodeRange { start: 0x41, end: 0x5A }, UnicodeRange { start: 0x100, end: 0x17F }]
}

#[test]
fn faces_that_share_a_cmap_table_share_its_coverage() {
    let reads = Cell::new(0);
    let first = Face { identity: Some((100, 400)), subtable: latin(), reads: &reads };
    let second = Face { identity: Some((100, 400)), subtable: latin(), reads: &reads };
    let mut shared = SharedTables::default();
    assert_eq!(shared.cmap_coverage(&first), latin_ranges());
    assert_eq!(shared.cmap_coverage(&second), latin_ranges());
    assert_eq!(reads.get(), 1, "the table of the second face was read again");
}

#[test]
fn a_table_at_another_place_or_of_another_length_is_another_table() {
    let reads = Cell::new(0);
    let kana = format12(&[(0x3040, 0x309F, 5)]);
    let a = Face { identity: Some((100, 400)), subtable: latin(), reads: &reads };
    let elsewhere = Face { identity: Some((900, 400)), subtable: kana.clone(), reads: &reads };
    let longer = Face { identity: Some((100, 500)), subtable: kana, reads: &reads };
    let mut shared = SharedTables::default();
    assert_eq!(shared.cmap_coverage(&a), latin_ranges());
    let hiragana = vec![UnicodeRange { start: 0x3040, end: 0x309F }];
    assert_eq!(shared.cmap_coverage(&elsewhere), hiragana);
    assert_eq!(shared.cmap_coverage(&longer), hiragana);
    assert_eq!(reads.get(), 3);
}

#[test]
fn a_face_that_cannot_say_where_its_cmap_lies_is_read_every_time() {
    let reads = Cell::new(0);
    let face = Face { identity: None, subtable: latin(), reads: &reads };
    let mut shared = SharedTables::default();
    assert_eq!(shared.cmap_coverage(&face), latin_ranges());
    assert_eq!(shared.cmap_coverage(&face), latin_ranges());
    assert_eq!(reads.get(), 2);
}

#[test]
fn a_cmap_that_gives_no_coverage_is_remembered_too() {
    let reads = Cell::new(0);
    let broken = Face { identity: Some((7, 7)), subtable: vec![0, 1, 2], reads: &reads };
    let mut shared = SharedTables::default();
    assert!(shared.cmap_coverage(&broken).is_empty());
    assert!(shared.cmap_coverage(&broken).is_empty());
    assert_eq!(reads.get(), 1);
}
