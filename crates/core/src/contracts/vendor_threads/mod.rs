//! Contract 1, vendor threads: a thread a vendor holds is one more window onto
//! a Beet [`Thread`](beet::prelude::Thread), as a browser tab and a terminal
//! are.
//!
//! Its people are [`ThreadActor`](beet::prelude::ThreadActor)s, what they say are
//! [`Post`](beet::prelude::Post)s, and an agent answers there as it does
//! anywhere. What is written here is only what a thread cannot know: where a
//! post is sent, and what the vendor calls it.
//!
//! | At the vendor | Is |
//! |---|---|
//! | a person, a bot | a `ThreadActor`, its id `slack:U123` |
//! | what is said, in or out | `Post`s, a text with a picture being two sharing an `origin` |
//! | an edit, a deletion | an `EditPost`, a `DeletePost` |
//! | a channel, a group, a direct line | a `Thread` |
//! | the address of one there | [`VendorThread`], [`VendorThreadId`], [`VendorPostId`] |
//! | something said and not yet taken in | [`VendorPost`] |
//!
//! Read [`provider`](VendorThreadProvider) first, then the types it answers in.
//! What arrives ([`PostArrival`]), the window it lands in ([`VendorWindow`])
//! and what is sent back ([`SentPost`]) follow.
mod arrival;
mod html;
mod markup;
mod provider;
mod sent;
mod types;
mod verbs;
mod window;

pub use arrival::*;
pub use html::*;
pub use markup::*;
pub use provider::*;
pub use sent::*;
pub use types::*;
pub use verbs::*;
pub use window::*;
