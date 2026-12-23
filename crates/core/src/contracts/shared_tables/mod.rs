//! Contract 5, shared tables: rows people also edit by hand.
//!
//! Not a Beet table store, whose promises on keys and preconditions no
//! spreadsheet keeps. Text stays text: a cell beginning `=` is written so that
//! it never runs.
//!
//! - [`tables`]: what an adapter writes, its types and the handle.
//! - [`table_verbs`]: its routes.
mod table_verbs;
mod tables;

pub use table_verbs::*;
pub use tables::*;
