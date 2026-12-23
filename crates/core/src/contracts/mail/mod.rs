//! Contract 2, mail: a mailbox's folders, messages and drafts.
//!
//! - [`mail_provider`]: what an adapter writes, moving MIME and mailbox state.
//! - [`mail_types`]: folders, searches and messages.
//! - [`mail_client`]: the handle, which builds and parses the messages.
//! - [`mime`]: the one place MIME is built and read.
//! - [`mail_entry`]: a mail as a Beet thread takes it.
//! - [`mail_verbs`]: its routes.
//!
//! A mailbox is not a thread's window. Folders, flags, drafts and recipients
//! have no place in one, and each reply is a draft a person consents to, so what
//! an agent says there is sent by `mail/send-draft` and never by being said.
mod mail_client;
mod mail_entry;
mod mail_provider;
mod mail_types;
mod mail_verbs;
mod mime;

pub use mail_client::*;
pub use mail_entry::*;
pub use mail_provider::*;
pub use mail_types::*;
pub use mail_verbs::*;
