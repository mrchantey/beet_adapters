#![doc = include_str!("README.md")]
mod api;
mod calendars;
mod event;
mod feed;
mod hook;
#[cfg(test)]
mod mock;
mod product;
mod types;

pub use product::*;
