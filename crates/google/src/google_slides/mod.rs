#![doc = include_str!("README.md")]
mod acts;
mod api;
mod draft;
mod layout;
#[cfg(test)]
mod mock;
mod product;
mod text;
mod types;
mod verbs;
mod write;
pub use crate::editor::GoogleReplacement;
pub use product::*;
pub use verbs::*;
