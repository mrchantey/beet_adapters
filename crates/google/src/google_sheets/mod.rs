#![doc = include_str!("README.md")]
mod api;
mod cell;
#[cfg(test)]
mod mock;
mod product;
mod table;
mod tables;
mod types;

pub use product::*;
