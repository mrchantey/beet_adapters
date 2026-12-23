#![doc = include_str!("README.md")]
mod drive;
mod feed;
mod link;
#[cfg(test)]
mod mock;
mod product;
mod socket;
mod types;
mod upload;

pub use product::*;
