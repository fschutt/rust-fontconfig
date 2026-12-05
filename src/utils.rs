use alloc::string::String;

/// Known font file extensions (lowercase).
pub const FONT_EXTENSIONS: &[&str] = &["ttf", "otf", "ttc", "woff", "woff2", "dfont"];

/// Size (in bytes) of the head/tail samples taken by `content_dedup_hash_u64`.
pub const CONTENT_DEDUP_SAMPLE_BYTES: usize = 4096;

/// Deterministic 64-bit "cheap" content hash derived from `(file_size, first 4 KiB, last 4 KiB)`.
pub fn content_dedup_hash_u64(bytes: &[u8]) -> u64 {
    let len = bytes.len();
    let head_len = len.min(CONTENT_DEDUP_SAMPLE_BYTES);
    let tail_len = (len - head_len).min(CONTENT_DEDUP_SAMPLE_BYTES);
    content_dedup_hash_parts(len, &bytes[..head_len], &bytes[len - tail_len..])
}

/// Computes [`content_dedup_hash_u64`] of a file of `len` bytes from its samples, for a caller that read only those.
///
/// - `head` is the first `min(len, 4096)` bytes of the file.
/// - `tail` is the last `min(len - head.len(), 4096)` bytes of the file.
pub fn content_dedup_hash_parts(len: usize, head: &[u8], tail: &[u8]) -> u64 {
    // Mix size first so two equal head+tail samples with different
    // lengths produce different hashes.
    let mut seed_buf = [0u8; 8];
    seed_buf.copy_from_slice(&(len as u64).to_le_bytes());
    let seed = content_hash_u64(&seed_buf);
    let head = content_hash_u64(head);
    let tail = content_hash_u64(tail);
    // Combine — wrapping_mul + xor avalanches the three sub-hashes
    // reasonably without needing a separate mixing function.
    const K: u64 = 0x9E3779B97F4A7C15;
    let mut h = seed;
    h ^= head;
    h = h.wrapping_mul(K);
    h ^= tail;
    h = h.wrapping_mul(K);
    h ^= h >> 33;
    h
}

/// Deterministic 64-bit content hash over an arbitrary byte slice.
pub fn content_hash_u64(bytes: &[u8]) -> u64 {
    // Golden-ratio multiplier; used by xxhash and others as a simple
    // avalanche-friendly constant.
    const K: u64 = 0x9E3779B97F4A7C15;

    let mut h: u64 = K ^ (bytes.len() as u64);
    let chunks = bytes.chunks_exact(8);
    let remainder = chunks.remainder();
    for chunk in chunks {
        let mut arr = [0u8; 8];
        arr.copy_from_slice(chunk);
        let v = u64::from_le_bytes(arr);
        h = h.wrapping_add(v).wrapping_mul(K);
        h ^= h >> 33;
    }
    // Fold in any 1..7 trailing bytes.
    let mut tail: u64 = 0;
    for (i, b) in remainder.iter().enumerate() {
        tail |= (*b as u64) << (i * 8);
    }
    h = h.wrapping_add(tail).wrapping_mul(K);
    h ^= h >> 33;
    h = h.wrapping_mul(K);
    h ^= h >> 33;
    h
}

/// Normalize a family/font name for comparison: lowercase, strip all non-alphanumeric characters.
pub fn normalize_family_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Check if a file has a recognized font extension.
#[cfg(feature = "std")]
pub fn is_font_file(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|ext| {
            let lower = ext.to_lowercase();
            FONT_EXTENSIONS.contains(&lower.as_str())
        })
        .unwrap_or(false)
}

/// Breadth-first walk of a directory yielding paths to files with recognized font extensions.
#[cfg(feature = "std")]
pub fn collect_font_files(root: &std::path::Path) -> alloc::vec::Vec<std::path::PathBuf> {
    let mut files = alloc::vec::Vec::new();
    walk_font_files(root, &mut |path| files.push(path));
    files
}

/// Like [`collect_font_files`], but hands each file to `found` as the walk meets it.
///
/// This lets the files of a big tree be processed while the rest of it is still being listed.
///
/// A directory is entered once. Its identity is its canonical path. A directory that is not a symbolic link
/// has the canonical path of its parent plus its own name, which needs no system call. Only the root and
/// the symbolic links are resolved with `canonicalize`.
#[cfg(feature = "std")]
pub fn walk_font_files(root: &std::path::Path, found: &mut dyn FnMut(std::path::PathBuf)) {
    use std::collections::{BTreeSet, VecDeque};
    use std::path::PathBuf;
    const MAX_DEPTH: usize = 32;

    let mut visited: BTreeSet<PathBuf> = BTreeSet::new();
    // Each entry: the directory, its canonical path and its depth.
    let mut queue: VecDeque<(PathBuf, PathBuf, usize)> = VecDeque::new();
    let root_identity = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    queue.push_back((root.to_path_buf(), root_identity, 0));
    while let Some((dir, identity, depth)) = queue.pop_front() {
        if !visited.insert(identity.clone()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            // The entry's type comes with the directory listing, which needs no extra system call or inode read.
            // Only a symbolic link is followed to see what it points to.
            let (is_dir, is_link) = match entry.file_type() {
                Ok(kind) if kind.is_symlink() => (path.is_dir(), true),
                Ok(kind) => (kind.is_dir(), false),
                Err(_) => (path.is_dir(), true),
            };
            if is_dir {
                if depth < MAX_DEPTH {
                    let child_identity = if is_link {
                        std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone())
                    } else {
                        identity.join(entry.file_name())
                    };
                    queue.push_back((path, child_identity, depth + 1));
                }
            } else if is_font_file(&path) {
                found(path);
            }
        }
    }
}

#[cfg(test)]
#[path = "utils_test.rs"]
mod utils_test;
