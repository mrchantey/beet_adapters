#![doc = include_str!("README.md")]
mod client;
mod feed;
#[cfg(test)]
mod mock;
mod product;
mod types;
mod verbs;
pub use client::GoogleMeetClient;
pub use product::*;
pub use types::*;
pub use verbs::*;
