//! What changed at a vendor, as requests to the scene's router.
//!
//! Polling comes first, since most Beet runtimes have no public address, and a
//! webhook or a socket only makes a change arrive sooner.
//!
//! ```mermaid
//! flowchart TD
//! 	poll["poll, by cursor or modified since"] --> land
//! 	socket["socket"] --> land
//! 	hook["webhook, its signature checked over raw bytes"] -->|proven| land["land the change and the cursor in one apply, repeats dropped"]
//! 	hook -->|its vendor signs nothing| poll
//! 	hook -->|proof failed| refuse["401, and nothing more"]
//! 	land --> ack["acknowledge, where the vendor keeps a queue"]
//! 	land --> send["request to the router, one item's in order"]
//! 	send -->|2xx or 404| done["finished"]
//! 	send -->|error| park["tried again by Backoff, then parked in changes/failed"]
//! ```
//!
//! - [`Change`] is what a feed answers and a handler is told of.
//! - [`ChangeFeedProvider`] is a resource asked for, [`ModifiedFeed`] one made
//!   of a listing by modified time, [`SnapshotFeed`] one of a listing that
//!   tells no time.
//! - [`ChangeSocket`] and [`ChangeHook`] are a resource sent.
//! - [`ChangeFeed`] lands all three, and sends what landed.
//! - [`WatchEnded`] is a vendor's answer that asking again cannot help.
//! - [`ChangeServer`] runs every feed beneath it, and [`ChangeRoutes`] does so
//!   when asked.
//!
//! A change is `POST changes/<resource>` with the params `event`, `item` and
//! `feed`, sent to the nearest router above the product's tag. A handler reads
//! the item again through the product's handle. It may be told twice, so it
//! must be safe to run twice.
mod arrival;
mod change_types;
mod dispatch;
mod feed;
mod feed_provider;
mod feed_rows;
mod hook;
mod hook_delivery;
mod hook_proof;
mod hook_registration;
mod modified_feed;
mod post_gate;
mod routes;
mod second_cursor;
mod server;
mod snapshot_feed;
mod socket;
mod watch_ended;
mod watched;

pub use arrival::*;
pub use change_types::*;
pub use feed::*;
pub use feed_provider::*;
pub use feed_rows::*;
pub use hook::*;
pub use hook_delivery::*;
pub use hook_proof::*;
pub use modified_feed::*;
pub use routes::*;
pub use second_cursor::*;
pub use server::*;
pub use snapshot_feed::*;
pub use socket::*;
pub use watch_ended::*;
