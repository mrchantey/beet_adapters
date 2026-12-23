//! Contract 4, files: a drive people keep folders and files in.
//!
//! Not a Beet blob store, where a rename is a new object and search, a vendor's
//! documents and links have nowhere to go. [`FileDriveStore`] lays a store over
//! one of its folders.
//!
//! - [`file_drive`]: what an adapter writes, its types and the handle.
//! - [`file_verbs`]: its routes.
mod file_drive;
mod file_verbs;

pub use file_drive::*;
pub use file_verbs::*;
