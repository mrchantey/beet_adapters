#![doc = include_str!("README.md")]

mod hook;
mod markup;
#[cfg(test)]
mod mock;
mod number;
mod product;
mod threads;
mod types;

pub use product::*;
