//! SKDrive engine: works out which files are only on this PC and which are really on Google.
//! It only reads rclone's buffer records. It never changes or deletes the user's files.
//!
//! Rule numbers in this crate refer to docs/feats/upload-status/design-engine.md, except in `progress` and `link`.
pub mod buffer;
pub mod engine;
pub mod link;
pub mod mounts;
pub mod progress;
pub mod tracker;
