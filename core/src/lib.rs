//! Domain types and pure logic for bkmrk.
//!
//! This crate knows nothing about iced, networking, or rendering. It owns the
//! bookmark model, link classification, preview parsing, search, and storage.

pub mod bookmark;
pub mod classify;
pub mod netscape;
pub mod preview;
pub mod query;
pub mod sample;
pub mod store;

pub use bookmark::{Bookmark, CURRENT_SCHEMA_VERSION, EnrichStatus, Kind, PreviewData};
pub use classify::{AddError, ParsedLink, canonical_url, classify, strip_tracking};
pub use query::{Sort, View, select, select_with_options, tag_counts};
pub use store::{ImportSummary, Library, merge_conflict};
