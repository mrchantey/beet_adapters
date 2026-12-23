//! Accounting: the invoices and payments of one business's books.
//!
//! Records money and never moves it. An invoice is taken back and made again,
//! never edited, and a contact is made through its
//! [`ContactBook`](crate::contracts::ContactBook).
mod accounting_client;
mod accounting_types;
mod accounting_verbs;
pub use accounting_client::*;
pub use accounting_types::*;
pub use accounting_verbs::*;
