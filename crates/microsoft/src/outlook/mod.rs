#![doc = include_str!("README.md")]
mod feed;
mod files;
mod folder;
mod mail;
#[cfg(test)]
mod mock;
mod product;
mod search;
mod types;

pub use product::*;
