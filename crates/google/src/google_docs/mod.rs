#![doc = include_str!("README.md")]
mod acts;
mod api;
mod comments;
#[cfg(test)]
mod mock;
mod passage;
mod product;
mod text;
mod types;
mod verbs;
mod write;
pub use crate::editor::GoogleReplacement;
pub use comments::*;
pub use product::*;
pub use verbs::*;
