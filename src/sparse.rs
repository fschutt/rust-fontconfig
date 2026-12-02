//! Reads only the parts of a font file that a scan needs.
//!
//! A scan needs the `head`, `OS/2`, `name` and `cmap` tables of every face and the first bytes of `post`.
//! Mapping the file lets the kernel read around every page the parser touches (readahead), which is slow
//! on a cold disk. [`SparseFile`] reads the requested ranges with positioned reads, and a [`SparseFace`]
//! hands them to the parser as the tables of one face.

use alloc::borrow::Cow;
use alloc::vec::Vec;
use std::fs::File;
use std::io;

use allsorts::{error::ParseError, tables::FontTableProvider};

/// Versions of a single-face `sfnt`: TrueType, OpenType with CFF outlines, and Apple's `true` and `typ1`.
const SFNT_VERSIONS: [u32; 4] = [0x0001_0000, u32::from_be_bytes(*b"OTTO"), u32::from_be_bytes(*b"true"), u32::from_be_bytes(*b"typ1")];
/// Magic number of a TrueType collection.
const TTC_MAGIC: u32 = u32::from_be_bytes(*b"ttcf");
/// Number of bytes read first. It usually holds the header of a collection and the table directories of its faces.
const FIRST_READ: u64 = 16 * 1024;
/// Maximum number of faces read from one collection, the same cap as the parser's.
const MAX_FACES: usize = 100;
/// Maximum number of tables read from one face.
const MAX_TABLES: usize = 512;
/// Largest table in bytes that is used. A larger table is treated as absent.
const MAX_TABLE_BYTES: u64 = 64 * 1024 * 1024;

#[cfg(unix)]
fn read_exact_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    while !buf.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(file, buf, offset)? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
        }
    }
    Ok(())
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// A font file read in ranges.
pub(crate) struct SparseFile {
    file: File,
    len: u64,
    /// The first `FIRST_READ` bytes, or the whole file if it is smaller.
    head: Vec<u8>,
}

impl SparseFile {
    /// Opens `file` and reads its first bytes.
    pub(crate) fn open(file: File) -> io::Result<Self> {
        let len = file.metadata()?.len();
        let first = usize::try_from(len.min(FIRST_READ)).unwrap_or(0);
        let mut head = alloc::vec![0u8; first];
        read_exact_at(&file, &mut head, 0)?;
        Ok(Self { file, len, head })
    }

    pub(crate) fn len(&self) -> u64 {
        self.len
    }

    /// Returns the file, for the paths that map it.
    pub(crate) fn into_file(self) -> File {
        self.file
    }

    /// Returns the whole file. This takes one read request, or none if the file fits in the first read.
    pub(crate) fn whole(&self) -> io::Result<Cow<'_, [u8]>> {
        self.range(0, self.len)
    }

    /// Returns the first bytes of the file.
    pub(crate) fn head(&self) -> &[u8] {
        &self.head
    }

    /// Whether the file is an `sfnt`, either a single face or a collection.
    /// Other formats, such as WOFF or a data fork, are unpacked by the parser.
    pub(crate) fn is_sfnt(&self) -> bool {
        match be_u32(&self.head, 0) {
            Some(magic) => magic == TTC_MAGIC || SFNT_VERSIONS.contains(&magic),
            None => false,
        }
    }

    /// Returns the bytes `offset..offset + len`, taken from the first read if they lie in it.
    fn range(&self, offset: u64, len: u64) -> io::Result<Cow<'_, [u8]>> {
        let end = offset.checked_add(len).ok_or(io::ErrorKind::InvalidData)?;
        if end > self.len {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if end <= self.head.len() as u64 {
            return Ok(Cow::Borrowed(&self.head[offset as usize..end as usize]));
        }
        let mut buf = alloc::vec![0u8; usize::try_from(len).map_err(|_| io::ErrorKind::InvalidData)?];
        read_exact_at(&self.file, &mut buf, offset)?;
        Ok(Cow::Owned(buf))
    }

    /// Returns the last `n` bytes of the file, or the whole file if it is smaller.
    pub(crate) fn tail(&self, n: usize) -> io::Result<Vec<u8>> {
        let n = n.min(usize::try_from(self.len).unwrap_or(usize::MAX));
        Ok(self.range(self.len - n as u64, n as u64)?.into_owned())
    }

    /// Returns the offsets of the offset tables of the faces: one offset for a single face, the collection's
    /// own offsets for a collection.
    pub(crate) fn face_offsets(&self) -> Option<Vec<u32>> {
        let magic = be_u32(&self.head, 0)?;
        if magic != TTC_MAGIC {
            return SFNT_VERSIONS.contains(&magic).then(|| alloc::vec![0]);
        }
        let count = (be_u32(&self.head, 8)? as usize).min(MAX_FACES);
        let header = self.range(12, 4 * count as u64).ok()?;
        (0..count).map(|i| be_u32(&header, 4 * i)).collect()
    }

    /// Returns the tables of the face whose offset table is at `offset`.
    pub(crate) fn face(&self, offset: u32) -> Option<SparseFace<'_>> {
        let head = self.range(u64::from(offset), 12).ok()?;
        let version = be_u32(&head, 0)?;
        if !SFNT_VERSIONS.contains(&version) {
            return None;
        }
        let count = usize::from(be_u16(&head, 4)?).min(MAX_TABLES);
        let directory = self.range(u64::from(offset) + 12, 16 * count as u64).ok()?;
        let mut tables = Vec::with_capacity(count);
        for i in 0..count {
            let at = 16 * i;
            let (tag, start, length) = (be_u32(&directory, at)?, be_u32(&directory, at + 8)?, be_u32(&directory, at + 12)?);
            // A table that does not lie in the file, or is too large, is treated as absent.
            if u64::from(start) + u64::from(length) <= self.len && u64::from(length) <= MAX_TABLE_BYTES {
                tables.push(TableRecord { tag, offset: u64::from(start), length: u64::from(length) });
            }
        }
        Some(SparseFace { file: self, tables })
    }
}

#[derive(Clone, Copy)]
struct TableRecord {
    tag: u32,
    offset: u64,
    length: u64,
}

/// One face of a [`SparseFile`]. Its tables are read on request.
pub(crate) struct SparseFace<'a> {
    file: &'a SparseFile,
    tables: Vec<TableRecord>,
}

impl SparseFace<'_> {
    fn record(&self, tag: u32) -> Option<TableRecord> {
        self.tables.iter().copied().find(|t| t.tag == tag)
    }

    /// Returns the offset and length of the table `tag` in the file. Faces that share a table report the same place.
    pub(crate) fn table_place(&self, tag: u32) -> Option<(u64, u64)> {
        self.record(tag).map(|record| (record.offset, record.length))
    }

    /// Returns at most the first `max` bytes of the table `tag`.
    pub(crate) fn prefix(&self, tag: u32, max: usize) -> Option<Cow<'_, [u8]>> {
        let record = self.record(tag)?;
        self.file.range(record.offset, record.length.min(max as u64)).ok()
    }

    /// Returns the best Unicode subtable of `cmap`, from its first byte to its end.
    ///
    /// `pick` chooses the subtable from the table's header (the version, the number of encoding records and
    /// the records) and returns its offset.
    pub(crate) fn cmap_subtable(&self, pick: impl Fn(&[u8]) -> Option<usize>) -> Option<Cow<'_, [u8]>> {
        let record = self.record(allsorts::tag::CMAP)?;
        let header_len = 4 + 8 * 64;
        let header = self.file.range(record.offset, record.length.min(header_len)).ok()?;
        let at = pick(&header)? as u64;
        if at >= record.length {
            return None;
        }
        let start = record.offset + at;
        let table_end = record.offset + record.length;
        // The length the subtable states, by format:
        // - formats 0, 2, 4 and 6: 16-bit length at offset 2
        // - formats 8, 10, 12 and 13: 32-bit length at offset 4
        // - format 14: 32-bit length at offset 2
        // A stated length below 8 or past the end of the table is ignored and the rest of the table is used.
        let first = self.file.range(start, (table_end - start).min(8)).ok()?;
        let format = be_u16(&first, 0)?;
        let said = match format {
            0 | 2 | 4 | 6 => be_u16(&first, 2).map(u64::from),
            8 | 10 | 12 | 13 => be_u32(&first, 4).map(u64::from),
            14 => be_u32(&first, 2).map(u64::from),
            _ => None,
        };
        let rest = table_end - start;
        let length = match said {
            Some(length) if length >= 8 && length <= rest => length,
            _ => rest,
        };
        self.file.range(start, length).ok()
    }
}

impl FontTableProvider for SparseFace<'_> {
    fn table_data(&self, tag: u32) -> Result<Option<Cow<'_, [u8]>>, ParseError> {
        match self.record(tag) {
            None => Ok(None),
            Some(record) => self
                .file
                .range(record.offset, record.length)
                .map(Some)
                .map_err(|_| ParseError::BadEof),
        }
    }

    fn has_table(&self, tag: u32) -> bool {
        self.record(tag).is_some()
    }

    fn table_tags(&self) -> Option<Vec<u32>> {
        Some(self.tables.iter().map(|t| t.tag).collect())
    }
}
