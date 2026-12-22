//! Reads anime release names and finds which AniList entry and episode they are.
//!
//! - [`parse_release`] reads one file, folder or torrent name.
//! - [`parse_path`] reads a whole path, where folders fill in what the file name leaves out.
//! - [`resolve`] finds the AniList entry and the episode's number in it. It makes no requests
//!   itself: the caller searches AniList through [`Catalogue`].
//!
//! ```
//! let file = nafuda::parse_path("Ao Ashi/[SubsPlease] Ao Ashi S2 - 05v2 (1080p).mkv")?;
//! assert_eq!((file.title.as_str(), file.season, file.episode), ("Ao Ashi", Some(2), 5));
//! # Ok::<(), nafuda::ParseError>(())
//! ```

mod path;
mod pattern;
mod release;
mod resolve;
mod similar;

pub use path::{FileInfo, ParseError, parse_path};
pub use release::{Format, Release, Skip, VIDEO_EXTENSIONS, parse_folder, parse_release};
pub use resolve::{Catalogue, Media, Resolved, SearchResults, Unresolved, resolve};

/// Runs the examples of the README as tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

/// Drops the compiled patterns, about 2 MB, until they are needed again. Worth calling after a
/// burst of names in a program that then sits idle; compiling them again takes about 10 ms.
pub fn release_memory() {
    let all = [release::patterns(), path::patterns(), resolve::patterns()];
    for pattern in all.concat() {
        pattern.release();
    }
}
