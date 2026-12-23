#![doc = include_str!("README.md")]
mod api;
mod feed;
mod folder;
mod mail;
#[cfg(test)]
mod mock;
mod product;
mod search;
mod types;

pub use product::*;
