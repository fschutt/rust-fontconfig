# Changelog

All notable changes to this project will be documented in this file.

## [5.4.0] - 2026-12-17

### Added
- Added `FcFontCache::build_from_dirs()` to build a cache from the font files below the given directories.

### Fixed
- `FcFontCache::build()` scans the default font directories when no `fonts.conf` gives a font directory. The user font directories of macOS, Linux and Windows use the home folder of the account when `HOME` or `USERPROFILE` is missing, and Windows reads `LOCALAPPDATA` first.
- Cantarell is no longer listed as a Linux monospace family.

## [5.3.1] - 2026-12-14

### Changed
- The crate lists only the crate type `rlib`. It listed `staticlib` and `cdylib` too, and cargo built both for every crate that depends on rust-fontconfig.
- The C libraries come from the new crate `rust-fontconfig-ffi` in `ffi/`. Build them with `cargo build --release -p rust-fontconfig-ffi`. The file names, the header and the functions are the same. `cargo build --features ffi` no longer makes them.
- The walk of a font directory calls `canonicalize` only for the root and for symbolic links. A walk of a big tree takes about 40% less time.

## [5.3.0] - 2026-12-03

### Breaking
- `FontIndexEntry` has the new public field `ranges_of`. A literal `FontIndexEntry { pattern, font_index }` needs `ranges_of: None`.
- `FcFontRegistry` has the new public fields `builder_threads` and `stats`, and one crate-private field. Make it with `FcFontRegistry::new()` or `new_with_config()`.

### Added
- Added `FcFontRegistry::set_builder_threads()` and `builder_thread_count()` to choose how many builder threads a scan starts. The default is unchanged: one fewer than the cores, at least one.
- Added `FcFontRegistry::scan_stats()` and `FcScanStats`, which report where a scan spends its time. They cover the scout's walk, the builders' phases and waits, and the manifest's read, decode and write.
- Added `registry.stats.set_record_files(true)` and `take_file_timings()` to keep the build time of every file.
- Added the `scan_profile` example. It scans the fonts of this machine and prints the scan statistics.
- Added `utils::content_dedup_hash_parts()` to compute `content_dedup_hash_u64()` from the head and tail samples of a file.
- Added the `scan_digest` example. It prints a digest of the patterns a scan finds.
- Added `FcParseFontFile()` to parse a font file by its path. It reads the file the way a scan does.
- Added `FcScanStats::first_claim`, the time the first builder began to parse a file.
- Added `utils::walk_font_files()`. It hands each font file to a callback as the walk finds it.
- Added `config::macos_font_asset_directories()` to list the font asset directories of a macOS `AssetsV2` directory.
- Added `FcFontRegistry::load_from_disk_cache_checked_at()` and `CacheLoadReport`. They load a manifest and return the counts of loaded, changed and missing entries.
- Added `FcInstanceStore`, `FcInstanceKey` and `FcFontCache::set_instance_store()` to keep the instances of `variable_instance()` between runs. A store's bytes are used only if they are a complete static font.

### Changed
- A scan reads only the tables it needs of an `sfnt` file, with positioned reads. These are the table directories, `head`, `OS/2`, the start of `post`, `name` and the best `cmap` subtable. A file of up to 256 KB is read whole, and WOFF and WOFF2 files are still mapped.
- Loading a manifest moves its patterns into the cache instead of cloning them. A list of unicode ranges that is already sorted and disjoint skips the sort and the copy.
- The scout takes an entry's type from its directory listing, not from one `stat` per entry.
- A scan works out the `cmap` coverage once per table of a font file. Faces that share a table share its coverage.
- The manifest format is version 4 (`FontManifest::CURRENT_VERSION`). Faces of a file that cover the same characters share one coverage through the public field `FontIndexEntry::ranges_of`. A version 3 manifest is scanned again once.

### Fixed
- Fixed the builders starting only after the scout had listed every directory. The scout now hands files to the builders in batches of 32 as its walk goes on, and each batch wakes them.
- Fixed the scan on macOS walking all of `/System/Library/AssetsV2`. Only its `com_apple_MobileAsset_Font*` directories hold fonts, and `config::font_directories()` and `FcFontCache::build()` now use only those.
- Fixed `FcFontRegistry::load_from_disk_cache_at` loading manifest entries whose font file changed or is missing. Such entries are left to the scan. `cache_loaded` is set only if no entry was stale, and the function otherwise returns `None`.

## [5.2.0] - 2026-11-23

### Added
- Added `FcDesktopFont` and `FcDesktopFonts` to parse desktop font preferences (Pango and Qt formats).
- Added `desktop-detect` feature to query Linux desktop font preferences via XDG Portal, GNOME, and KDE.
- Added `FcFallbackConfig::{set_generic, prefer, prefer_for}` and `FcFontCache::modify_fallback_config`.
- Added `FcFontCache::variation()` to read variable font axes from `fvar`.
- Added `FcFontCache::variable_instance()` to generate static synthetic faces for chosen axis values.
- Added standalone `FcReadVariation()` and `FcCreateVariableInstance()` functions for raw font bytes.
- Added `FC_MAX_INSTANCES_PER_FACE` and `FC_MAX_INSTANCE_BYTES_PER_FACE` cache limits.
- Added `FcFontCache::add_font_dir()` to add the fonts of a directory to the cache.

## [5.1.0] - 2026-11-21

### Breaking
- `FcFont::bytes` is `Arc<[u8]>` (was `Vec<u8>`): a literal `FcFont { bytes: vec, .. }` needs `.into()`. Reading the bytes as a slice is unchanged.

### Changed
- The bytes of a memory font are one shared allocation: `get_font_by_id`, `get_memory_font` and `get_font_bytes` hand out the same `Arc` instead of a copy; `FcParseFontBytes` copies once per call, and the faces of one file share it.

### Added
- `FcParseFontPatterns(&[u8]) -> Option<Vec<FcPattern>>`: the patterns of a font file without copying its bytes.

## [5.0.2] - 2026-10-29

### Fixed
- macOS / iOS script fallbacks try faces with OpenType GSUB first: Arabic takes Times New Roman (serif) or Arial / Tahoma (sans-serif) before Geeza Pro, Thai takes Sukhumvit Set / Tahoma before Thonburi. Geeza Pro and Thonburi shape only through AAT `morx`, so an OpenType shaper left their text unjoined; they stay last for their coverage.
- Devanagari gets its own preference (Kohinoor Devanagari, ITF Devanagari) instead of the coverage ranking's AAT-only Devanagari MT.

## [5.0.1] - 2026-10-06

### Added
- `FcFontRegistry::wait_for_fonts`: the waiting half of `request_fonts` - loads the stacks' families and resolves no chain.

### Fixed
- `request_and_resolve_with_scripts` no longer resolves (and memoizes) a default-script chain per call before the one asked for. A default-script chain holds every script group's fonts with their whole coverage: about 2 MB each with CJK fonts installed.

## [5.0.0] - 2026-09-03

### Breaking
- `FontFallbackChain::unicode_fallbacks` is `Vec<ScriptFallbackGroup>`; new `last_resort`; `CssFallbackGroup::script_fonts`.
- `resolve_char` returns `None` when nothing covers the character; set `FcFallbackConfig::last_resort` for a `.notdef` font.
- `query` ranks style before coverage and never prefers wider fonts.
- `FcPattern::unicode_ranges` is exact cmap coverage; disk manifest v3 (a v2 manifest is rescanned).
- `list()` is registration order; identical patterns from different files are separate records.
- `PatternMatch` discriminants pinned to the C header (`True=0`, `False=1`, `DontCare=2`).
- `scout_thread`/`builder_thread` are `pub(crate)`.

### Added
- `FcFallbackConfig`: generic families, substitutions, per-script preferences, last resort, default generic. `os_defaults`, `empty`, `merge_defaults`, `absorb_system_aliases`, `candidate_families`.
- `GenericFamily` (13 CSS generics: `from_css`, `as_css`, `parent`); `FcScriptFallback`.
- `FcFontCache::{fallback_config, set_fallback_config, with_fallback_config}`; `FcFontRegistry::new_with_configs`.
- `FcSystemConfig::{parse_tree, from_system}`: fonts.conf tree, on every platform.
- `FontFallbackChain::{empty, resolve_codepoint, fonts}`; `fallback::RankKey`.
- `FcFontRegistry::set_persist_on_complete`.
- `utils::collect_font_files`.
- CI row `cache,async-registry,parsing`; tag-triggered release workflow.

### Changed
- Fallback chains are per script (#26): CSS tier (generics carry per-script preferred fonts) → per-block script tier → last resort. Ranked by coverage of the block, style, dedication, narrowness — never breadth.
- `resolve_char`/`query_for_text` read only the chain: no lock, no clone per character.
- Coverage comes from cmap segments (formats 4/12 exact); OS/2 `ulUnicodeRange` is not consulted; block probes removed.
- Registry prefetch is `candidate_families(stack, scripts)` — what the chain can contain.
- `FcFontRegistry::new()` reads fonts.conf dirs and aliases.
- Both scanners use one cycle-safe, extension-filtered walk.
- One record per font: `metadata` is the store; dedup on insert; `by_path` index.

### Fixed
- Relative fonts.conf `<include>` resolved against the CWD; now `$FONTCONFIG_PATH`, then the config dir. Deterministic include order, cycle guard.
- `build_complete` could flip while parses were in flight (`in_flight` counter).
- Lost condvar wake-ups on `scan_complete`/`build_complete` (published under `completed_paths`).
- Lazy-mode builder threads leaked; threads hold a `Weak` now.
- Fonts loaded from the manifest were missing from the family index.
- Duplicate registrations overwrote and orphaned ids.
- `FcFontRenderConfig` `Eq`/`Ord` consistency (clippy `derive_ord_xor_partial_ord`).
- OS/2 bit table was misaligned from bit 12 (table removed).
- Panics no longer unwind into C: `catch_unwind` in every export; `clippy --all-features` passes.
- Disk-cache tests are compiled out under `single-thread-unsafe-locks`; autosave test is Unix-only.
- `has_*_ranges` test overlap with the block.

### Removed
- Token-fuzzy path (`fuzzy_query_by_name`, token index), `find_unicode_fallbacks`, `calculate_font_similarity_score`, `query_internal*`, `system_aliases` state, OS/2 range table, cmap block probes, web-lift last-resort branches, the pattern-keyed map.
- Workflows `c-bindings.yml` and `rust.yml` (duplicates of `ci.yml`).

### Deprecated
- `OperatingSystem::{get_serif_fonts, get_sans_serif_fonts, get_monospace_fonts, expand_generic_family}`, `expand_font_families`, `FcFontCache::{expand_font_families_config_first, system_alias_prefs, resolve_font_chain_with_os}` — thin wrappers over `FcFallbackConfig::os_defaults`.

### Upgrade notes
- Inject the tables: `FcFontRegistry::new_with_configs(FcScanConfig::os_defaults(os), FcFallbackConfig::os_defaults(os))` or `cache.set_fallback_config(..)`.
- A font for uncovered characters: `FcFallbackConfig::last_resort`.
- First run after upgrading rescans (manifest v3).

### Tests
- `tests/issue_26_unicode_fallback_ranking.rs`, `tests/registry_completion.rs`, fonts.conf tree, coverage exactness, walk cycle, header parity, one-record-per-font.

## [4.6.0] - 2026-08-29

### Added
- `FcScanConfig { font_dirs, priority_families }` and `FcFontRegistry::new_with_config` to inject scan targets instead of guessing them.
- `FcScanConfig::os_defaults`, `FcScanConfig::empty`, `FcScanConfig::priority_token_sets`, and `FcFontRegistry::scan_dirs()`.

## [4.5.0] - 2026-08-06

### Performance
- Indexed family lookups (`family_index: BTreeMap<String, Vec<FontId>>`), turning O(fonts) lookups into O(1).

## [4.4.11] - 2026-08-04

- Parse fonts.conf `<alias><prefer>`; generic families resolve config-first (`expand_font_families_config_first`, `system_alias_prefs`).

## [4.4.10] - 2026-07-29

- `single-thread-unsafe-locks`: `spawn_scout_and_builders` is a no-op; spawning threads under the feature is UB.

## [4.4.9] - 2026-07-29

### Fixed
- Fonts without an OS/2 table are no longer rejected during parsing (OS/2 is optional in TrueType).

## [4.4.8] - 2026-07-28

### Fixed
- Font coverage is now cmap-authoritative rather than capped by OS/2 claims, fixing missing fonts.

### Added
- `FcFontCache::query_with_fallback`: A total resolve mirroring the `fc-match` contract.
- `FcFontCache::normalize_unicode_ranges`: Coalesce ranges into a sorted, disjoint set.

### Performance
- Fast-path cmap block probing stops as soon as a block's verdict is decided.

## [4.4.7] - 2026-07-23

- Concrete family names resolve by normalized exact family match; no more substring leaks ("Noto Sans" → "Noto Sans JP").

## [4.4.6] - 2026-07-17

- Registry waits are wasm-safe (`Instant::now` aborts on browser wasm; deadlines are born expired there).

## [4.4.5] - 2026-07-14

- Depend on `allsorts-azul` 0.17 so consumers link one copy.

## [4.4.4] - 2026-06-11

- In-memory fonts registered with empty `unicode_ranges` get coverage from their cmap and resolve on caches without system fonts.

## [4.4.3] - 2026-06-06

- ASCII-lowercase font-name matching.
- `single-thread-unsafe-locks` feature: `StLock` no-atomic lock bypass for single-threaded (azul web) builds.

## [4.4.2] - 2026-05-30

- iOS: enumerate fonts via `CTFontCollection` (iOS 7+), not the macOS-only API.

## [4.4.1] - 2026-05-26

- No rayon on wasm (target-gated off).
- README and crate docs updated for the 4.x API.

## [4.4.0] - 2026-05-23

### Changed
- Bumped `allsorts-azul` to 0.16.4.

### Fixed
- Fixed WASM builds by properly gating `mmapio` usage.
- Realigned C bindings (`ffi`) to the v4.x shared-cache API.
- Fixed dead-code warnings.
- Updated macOS/iOS `test_operating_system_font_expansion` assertions.

## [4.3.0] - 2026-05-23

- iOS and Android system-font discovery.

## [4.2.1] - 2026-04-18

### Fixed
- Fixed `build_queue` leak in `FcFontRegistry::request_fonts` after `build_complete`.

### Added
- Optional fine-grained heap probes inside `request_fonts` via `AZ_PROFILE` and `AZ_PROFILE_OUT`.
- `FcFontCache::chain_cache_len()`.

## [4.2.0] - 2026-04-16

- cmap-probe fast path (`request_fonts_fast`, `FcParseFontFaceFast`).
- Scout publishes per directory.

## [4.1.0] - 2026-04-16

- `FcFontCache` is shared state behind `Arc`; `shared_cache()` replaces `into_fc_font_cache`.
- Lazy-scout builder fix.
- `std` is always on.

## [4.0.0] - 2026-04-15

- Breaking: `allsorts-azul` dependency.
- Scripts-hint chain: `resolve_font_chain_with_scripts`, `DEFAULT_UNICODE_FALLBACK_SCRIPTS`.
- `FcFontRegistry::wait_for_scout`.

## [3.3.0] - 2026-04-14

### Added
- `FcFontCache::get_font_bytes_arc`: Returns font bytes as a deduplicated shared `Arc<[u8]>`.
- `FcFontPath::bytes_hash`: 64-bit content hash of file byte contents for deduplication.
- `DEFAULT_UNICODE_FALLBACK_SCRIPTS`: The 7 script blocks pulled in by default.
- `FcFontCache::resolve_font_chain_with_scripts`: Allows overriding or omitting the default Unicode fallbacks via `scripts_hint`.
- `utils::content_hash_u64`: Stable 64-bit byte hash.

### Changed
- Bumped `FontManifest::CURRENT_VERSION` to `2` to persist `bytes_hash`.
- Added `bytes_hash` field to `FontCacheEntry`.

## [3.2.1] - 2026-04-11

- `process_path` gated to `std`+`parsing` (used cross-platform).

## [3.2.0] - 2026-04-11

- `parsing`, `multithreading`, `cache` are opt-in features, not defaults.

## [3.1.0] - 2026-04-07

- Populate `unicode_fallbacks` for CJK, Arabic, Cyrillic, Devanagari.
- `parsing` implies `std`; `xmlparser` Linux-only; CI fixes for MSVC/Windows.

## [3.0.0] - 2026-04-02

- Per-font DPI/rendering config from fonts.conf (#16).
- FFI: `#[repr(C)]` on `UnicodeRange`; Vec capacity UB fixed.
- Dedup of lib.rs/ffi.rs/multithread.rs (-1057 lines); `scoring.rs`, `utils.rs` extracted.
- Single `progress` condvar replaces the FontRequest system.
- C registry example built and run in CI on all platforms.

## [2.0.0] - 2026-02-14

### Breaking Changes
- **`FontId`**: Now uses `AtomicU128` instead of `SystemTime` for deterministic IDs.

### Added
- **`FcFontRegistry`**: Async font registry (`async-registry` feature) with `request_fonts`, `spawn_scout_and_builders`, `progress`.
- **Disk cache**: Bincode-based disk cache (`cache` feature).
- **`FcFontCache::build_with_families`**: Selective font scanning.
- **`Debug` impl for `FcFontRegistry`**.

### Fixed
- Fixed italic font race condition in `FcFontRegistry`.
- Prefer `Normal` over `Italic` variants when style is `DontCare`.
- `query()` prefers memory fonts over disk fonts on equal match.
- Fixed Arial Regular test pattern expectations.

## [1.2.2] - 2025-12-01

### Added

- `FcParseFontBytes`: Parse in-memory font data without building a full cache.

## [1.2.1] - 2025-11-26

### Fixed
- **Issue #15**: Windows font paths use `SystemRoot`/`WINDIR` instead of assuming `C:`.
- **Issue #17**: Removed duplicate `FcFontCache::build()` implementation.
- **Issue #18**: Fixed compilation when the `parsing` feature is disabled.

## [1.2.0] - 2025-06-03

### Breaking Changes
- **`resolve_font_chain()`**: Signature changed, `text` parameter removed.
- **`query_all()` removed**: Replaced with `cache.list().into_iter().filter(...)`.
- **`query_for_text()` moved**: Now belongs to `FontFallbackChain` instead of `FcFontCache`.

### Added
- **`FontFallbackChain::resolve_text()`** and **`FontFallbackChain::resolve_char()`**.
- **`CssFallbackGroup` struct**: Groups fonts by their CSS source name.
- **Font chain caching**: Caches chains based on identical CSS font-family stacks.

### Changed
- Refactored API to separate font chain resolution from text-to-font mapping (for better caching and semantic parity with CSS).

## [1.1.0] - 2025-11-25

### Added

- Better font resolution algorithms
- Performance improvements for font matching

## [1.0.4] - 2025-11-24

- Update to regular allsorts.

## [1.0.3] - Previous

### Added

- Derive `Hash` on public types

## [1.0.2] - Previous

- Bug fixes and improvements

## [1.0.1] - Previous

- Bug fixes

## [1.0.0] - Previous

- Initial stable release
- Font matching by name, family, and style properties
- Unicode range support
- In-memory font loading
- C API bindings
- Cross-platform support (Windows, macOS, Linux, WASM)
