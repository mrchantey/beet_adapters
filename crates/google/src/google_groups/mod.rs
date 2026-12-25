#![doc = include_str!("README.md")]
mod client;
#[cfg(test)]
mod mock;
mod product;
mod reader;
mod types;
mod verbs;
pub use client::GoogleGroupsClient;
pub use product::*;
pub use types::*;
pub use verbs::*;
