//! Tests that a Linux with no usable fontconfig configuration still finds its fonts, and that generic families resolve from them.

use super::*;

use std::path::PathBuf;

const INSTRUMENT_SERIF: &[u8] = include_bytes!("../tests/fixtures/InstrumentSerif-Regular.ttf");
const RED_HAT_MONO: &[u8] = include_bytes!("../tests/fixtures/RedHatMono-VariableFont_wght.ttf");
const CANTARELL: &[u8] = include_bytes!("../tests/fixtures/Cantarell-VF.otf");

/// A fresh directory in the temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "rust-fontconfig-scan-{}-{}",
            test,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn with(self, file: &str, bytes: &[u8]) -> Self {
        std::fs::write(self.0.join(file), bytes).unwrap();
        self
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn families(patterns: impl IntoIterator<Item = FcPattern>) -> Vec<String> {
    let mut names: Vec<String> = patterns
        .into_iter()
        .filter_map(|pattern| pattern.family)
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The first face the cache gives the CSS entry `family`, by its family name.
fn first_face(cache: &FcFontCache, family: &str) -> Option<String> {
    let chain = cache.resolve_font_chain(
        &[family.to_string()],
        FcWeight::Normal,
        PatternMatch::False,
        PatternMatch::False,
        &mut Vec::new(),
    );
    let face = chain.css_fallbacks.first()?.fonts.first()?;
    cache.get_metadata_by_id(&face.id)?.family
}

/// A configuration file that lists `body`, parsed the way the system's is.
fn config_with(dir: &TempDir, body: &str) -> FcSystemConfig {
    let root = dir.0.join("fonts.conf");
    std::fs::write(
        &root,
        format!("<?xml version=\"1.0\"?>\n<fontconfig>\n{body}\n</fontconfig>\n"),
    )
    .unwrap();
    FcSystemConfig::parse_tree(&root).expect("the configuration parses")
}

#[test]
fn with_no_configuration_the_default_directories_are_scanned() {
    let defaults = TempDir::new("none").with("InstrumentSerif.ttf", INSTRUMENT_SERIF);
    let (faces, render_configs, aliases) = FcScanDirectories(None, &[defaults.0.clone()]);
    assert_eq!(
        families(faces.into_iter().map(|(pattern, _)| pattern)),
        ["Instrument Serif"]
    );
    assert!(render_configs.is_empty() && aliases.is_empty());
}

#[test]
fn a_configuration_that_lists_no_directory_leaves_the_default_ones_and_keeps_its_aliases() {
    let home = TempDir::new("nodir");
    let defaults = TempDir::new("nodir-defaults").with("RedHatMono.ttf", RED_HAT_MONO);
    let config = config_with(
        &home,
        "<alias><family>serif</family><prefer><family>Instrument Serif</family></prefer></alias>",
    );
    assert!(config.font_dirs.is_empty(), "the file lists no <dir>");
    let (faces, _, aliases) = FcScanDirectories(Some(config), &[defaults.0.clone()]);
    assert_eq!(
        families(faces.into_iter().map(|(pattern, _)| pattern)),
        ["Red Hat Mono"]
    );
    assert!(
        aliases.contains_key("serif"),
        "the alias of the configuration stays: {aliases:?}"
    );
}

#[test]
fn a_configuration_whose_directories_hold_no_font_leaves_the_default_ones() {
    let home = TempDir::new("empty");
    let empty = TempDir::new("empty-dir");
    let defaults = TempDir::new("empty-defaults").with("Cantarell.otf", CANTARELL);
    let config = config_with(&home, &format!("<dir>{}</dir>", empty.0.display()));
    assert_eq!(config.font_dirs, [empty.0.clone()]);
    let (faces, _, _) = FcScanDirectories(Some(config), &[defaults.0.clone()]);
    assert_eq!(
        families(faces.into_iter().map(|(pattern, _)| pattern)),
        ["Cantarell"]
    );
}

#[test]
fn the_directories_of_a_configuration_win_over_the_default_ones() {
    let home = TempDir::new("wins");
    let configured = TempDir::new("wins-dir").with("InstrumentSerif.ttf", INSTRUMENT_SERIF);
    let defaults = TempDir::new("wins-defaults").with("RedHatMono.ttf", RED_HAT_MONO);
    let config = config_with(&home, &format!("<dir>{}</dir>", configured.0.display()));
    let (faces, _, _) = FcScanDirectories(Some(config), &[defaults.0.clone()]);
    assert_eq!(
        families(faces.into_iter().map(|(pattern, _)| pattern)),
        ["Instrument Serif"],
        "the default directories are not scanned"
    );
}

#[test]
fn a_cache_built_from_directories_holds_their_fonts() {
    let dir = TempDir::new("dirs")
        .with("InstrumentSerif.ttf", INSTRUMENT_SERIF)
        .with("Cantarell.otf", CANTARELL);
    let cache = FcFontCache::build_from_dirs(&[dir.0.clone(), dir.0.join("absent")]);
    let names = families(cache.list().into_iter().map(|(pattern, _)| pattern));
    assert_eq!(names, ["Cantarell", "Instrument Serif"]);
}

#[test]
fn generic_families_resolve_from_the_only_font_there_is() {
    let dir = TempDir::new("only").with("InstrumentSerif.ttf", INSTRUMENT_SERIF);
    let cache = FcFontCache::build_from_dirs(&[dir.0.clone()]);
    for generic in ["sans-serif", "serif", "monospace", "system-ui"] {
        assert_eq!(
            first_face(&cache, generic).as_deref(),
            Some("Instrument Serif"),
            "{generic} resolves to a face of the fonts found"
        );
    }
}

/// The faces of the cache with their fixed-pitch flag, and the groups of the chain of `generic` with the family of each
/// face, for the message of a failed assertion.
fn describe(cache: &FcFontCache, generic: &str) -> String {
    let faces: Vec<_> = cache
        .list()
        .into_iter()
        .map(|(pattern, _)| (pattern.family, pattern.monospace))
        .collect();
    let chain = cache.resolve_font_chain(
        &[generic.to_string()],
        FcWeight::Normal,
        PatternMatch::False,
        PatternMatch::False,
        &mut Vec::new(),
    );
    let groups: Vec<_> = chain
        .css_fallbacks
        .iter()
        .map(|group| {
            let families: Vec<_> = group
                .fonts
                .iter()
                .map(|face| cache.get_metadata_by_id(&face.id).and_then(|p| p.family))
                .collect();
            (group.css_name.clone(), families)
        })
        .collect();
    format!("faces {faces:?}, chain of {generic} {groups:?}")
}

#[test]
fn monospace_goes_to_the_fixed_pitch_face() {
    let dir = TempDir::new("mono")
        .with("InstrumentSerif.ttf", INSTRUMENT_SERIF)
        .with("Cantarell.otf", CANTARELL)
        .with("RedHatMono.ttf", RED_HAT_MONO);
    let cache = FcFontCache::build_from_dirs(&[dir.0.clone()]);
    for generic in ["monospace", "ui-monospace"] {
        assert_eq!(
            first_face(&cache, generic).as_deref(),
            Some("Red Hat Mono"),
            "{}",
            describe(&cache, generic)
        );
    }
    assert_ne!(
        first_face(&cache, "sans-serif").as_deref(),
        Some("Red Hat Mono"),
        "a proportional entry is no reason to take the fixed-pitch face: {}",
        describe(&cache, "sans-serif")
    );
}

/// The table of each OS is tried on every host: the names it lists for monospace are fixed-pitch families, so a
/// proportional face that is installed (Cantarell) does not come before the fixed-pitch one.
#[test]
fn on_every_table_monospace_goes_to_the_fixed_pitch_face() {
    let dir = TempDir::new("tables")
        .with("Cantarell.otf", CANTARELL)
        .with("RedHatMono.ttf", RED_HAT_MONO);
    let cache = FcFontCache::build_from_dirs(&[dir.0.clone()]);
    for os in [
        OperatingSystem::Linux,
        OperatingSystem::Windows,
        OperatingSystem::MacOS,
    ] {
        cache.set_fallback_config(FcFallbackConfig::os_defaults(os));
        for generic in ["monospace", "ui-monospace"] {
            assert_eq!(
                first_face(&cache, generic).as_deref(),
                Some("Red Hat Mono"),
                "{os:?}: {}",
                describe(&cache, generic)
            );
        }
    }
}
