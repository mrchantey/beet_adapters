#![doc = include_str!("README.md")]
mod api;
mod contacts;
mod feed;
#[cfg(test)]
mod mock;
mod person;
mod product;
mod reader;
pub use product::*;
