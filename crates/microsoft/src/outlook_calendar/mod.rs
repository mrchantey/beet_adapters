#![doc = include_str!("README.md")]
mod calendars;
mod event;
mod feed;
#[cfg(test)]
mod mock;
mod product;
mod recurrence;
mod types;

pub use product::*;
