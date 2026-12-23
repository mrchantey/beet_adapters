#![doc = include_str!("README.md")]
mod api;
mod feed;
mod markup;
#[cfg(test)]
mod mock;
mod product;
mod threads;
mod types;
pub use product::*;
