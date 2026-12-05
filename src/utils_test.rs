use super::*;

#[test]
fn font_extensions_covers_common_formats() {
    for ext in &["ttf", "otf", "ttc", "woff", "woff2"] {
        assert!(FONT_EXTENSIONS.contains(ext), "missing extension: {}", ext);
    }
}

#[cfg(feature = "std")]
#[test]
fn is_font_file_recognizes_fonts() {
    use std::path::Path;
    assert!(is_font_file(Path::new("Arial.ttf")));
    assert!(is_font_file(Path::new("NotoSans.otf")));
    assert!(is_font_file(Path::new("Font.TTC"))); // case insensitive
    assert!(is_font_file(Path::new("web.woff2")));
}

#[cfg(feature = "std")]
#[test]
fn is_font_file_rejects_non_fonts() {
    use std::path::Path;
    assert!(!is_font_file(Path::new("readme.txt")));
    assert!(!is_font_file(Path::new("image.png")));
    assert!(!is_font_file(Path::new("no_extension")));
}

/// Makes an empty directory of its own under the temp directory.
#[cfg(feature = "std")]
fn temp_tree(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rfc-walk-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a directory in the temp directory");
    dir
}

#[cfg(feature = "std")]
#[test]
fn walk_finds_the_fonts_of_nested_directories_and_skips_other_files() {
    let root = temp_tree("nested");
    std::fs::create_dir_all(root.join("a/b")).unwrap();
    for file in ["top.ttf", "a/one.otf", "a/b/two.woff2", "a/notes.txt", "a/b/image.png"] {
        std::fs::write(root.join(file), b"").unwrap();
    }
    let mut found = collect_font_files(&root);
    found.sort();
    let names: Vec<_> = found
        .iter()
        .map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(names, ["a/b/two.woff2", "a/one.otf", "top.ttf"]);
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(all(feature = "std", unix))]
#[test]
fn walk_enters_a_directory_once_when_symbolic_links_lead_back_to_it() {
    use std::os::unix::fs::symlink;
    let root = temp_tree("links");
    std::fs::create_dir_all(root.join("real")).unwrap();
    std::fs::write(root.join("real/font.ttf"), b"").unwrap();
    // A loop back to the root and a second way to reach `real`.
    symlink(&root, root.join("real/loop")).unwrap();
    symlink(root.join("real"), root.join("alias")).unwrap();
    let found = collect_font_files(&root);
    assert_eq!(found.len(), 1, "one font, found once: {found:?}");
    let _ = std::fs::remove_dir_all(&root);
}
