//! SKDrive engine: works out which files are only on this PC and which are really on Google.
//! That part only reads rclone's buffer records, and never changes or deletes the user's files.
//!
//! `cancel` stops downloads and takes back new uploads when asked.
//!
//! `keep` holds the storage choices. It alone keeps, refreshes, sends and clears copies.
//!
//! Rule numbers in this crate refer to docs/feats/upload-status/design-engine.md, except in `progress`, `link`, `here`, `downloads`, `cancel` and `keep`.
pub mod ask;
pub mod buffer;
pub mod cancel;
pub mod downloads;
pub mod engine;
pub mod google;
pub mod here;
pub mod keep;
pub mod link;
pub mod mounts;
pub mod progress;
mod opens;
pub mod policy;
pub mod tracker;
