#![doc = include_str!("README.md")]

mod api;
#[cfg(test)]
mod mock;
mod product;
mod social;
mod types;

pub use product::*;
