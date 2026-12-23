#![doc = include_str!("README.md")]
mod hook;
#[cfg(test)]
mod mock;
mod product;

pub use product::*;
