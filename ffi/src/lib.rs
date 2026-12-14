//! The C API of rust-fontconfig as a static and a shared library.
//!
//! The functions are defined in `rust_fontconfig::ffi`, behind the feature `ffi`. This crate links
//! them into the libraries that C programs use. The header is `rust_fontconfig.h` in this folder.
//!
//! ```text
//! cargo build --release -p rust-fontconfig-ffi
//! ```

pub use rust_fontconfig::ffi::*;
