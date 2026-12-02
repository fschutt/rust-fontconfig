//! Tests that the manifest writes the coverage shared by the faces of a file once.

use super::*;

use crate::UnicodeRange;

fn range(start: u32, end: u32) -> UnicodeRange {
    UnicodeRange { start, end }
}

fn face(index: usize, ranges: Vec<UnicodeRange>) -> FontIndexEntry {
    FontIndexEntry {
        pattern: FcPattern { unicode_ranges: ranges, ..FcPattern::default() },
        font_index: index,
        ranges_of: None,
    }
}

fn latin() -> Vec<UnicodeRange> {
    vec![range(0x20, 0x7E), range(0xA0, 0x17F)]
}

fn kana() -> Vec<UnicodeRange> {
    vec![range(0x3040, 0x30FF)]
}

#[test]
fn a_face_with_the_coverage_of_an_earlier_face_refers_to_it() {
    let mut faces = vec![face(0, latin()), face(1, kana()), face(2, latin()), face(3, kana()), face(4, latin())];
    share_coverage(&mut faces);
    let refs: Vec<Option<usize>> = faces.iter().map(|f| f.ranges_of).collect();
    assert_eq!(refs, vec![None, None, Some(0), Some(1), Some(0)]);
    // The first face with a coverage keeps all of it; the faces that refer to it keep none.
    assert_eq!(faces[0].pattern.unicode_ranges, latin());
    assert_eq!(faces[1].pattern.unicode_ranges, kana());
    assert!(faces[2].pattern.unicode_ranges.is_empty());
    assert!(faces[3].pattern.unicode_ranges.is_empty());
    assert!(faces[4].pattern.unicode_ranges.is_empty());
}

#[test]
fn expanding_gives_every_face_its_coverage_back() {
    let original = vec![face(0, latin()), face(1, kana()), face(2, latin()), face(3, kana()), face(4, Vec::new())];
    let mut faces = original.clone();
    share_coverage(&mut faces);
    expand_coverage(&mut faces);
    for (got, want) in faces.iter().zip(&original) {
        assert_eq!(got.pattern.unicode_ranges, want.pattern.unicode_ranges, "face {}", want.font_index);
    }
}

#[test]
fn faces_without_coverage_refer_to_nothing_and_a_damaged_reference_stays_empty() {
    let mut faces = vec![face(0, Vec::new()), face(1, Vec::new())];
    share_coverage(&mut faces);
    assert!(faces.iter().all(|f| f.ranges_of.is_none()), "an empty coverage is not shared");
    // A reference to itself, to a later face or to a face that does not exist leaves the coverage empty.
    let mut damaged = vec![face(0, latin()), face(1, Vec::new()), face(2, Vec::new())];
    damaged[0].ranges_of = Some(0);
    damaged[1].ranges_of = Some(2);
    damaged[2].ranges_of = Some(40);
    expand_coverage(&mut damaged);
    assert_eq!(damaged[0].pattern.unicode_ranges, latin());
    assert!(damaged[1].pattern.unicode_ranges.is_empty());
    assert!(damaged[2].pattern.unicode_ranges.is_empty());
}
