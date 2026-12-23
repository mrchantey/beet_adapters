//! The conversations a Page and an Instagram account have alike, read by one
//! [Conversations API](https://developers.facebook.com/documentation/business-messaging/messenger-platform/conversations)
//! and answered by one
//! [Send API](https://developers.facebook.com/documentation/business-messaging/messenger-platform/reference/messenger-platform-send-api).
mod link;
#[cfg(test)]
pub(crate) mod mock;
mod platform;
mod posts;
mod threads;
mod types;

pub(crate) use link::*;
pub(crate) use platform::*;
pub(crate) use posts::*;
pub(crate) use threads::*;
#[cfg(feature = "instagram")]
pub(crate) use types::InboxOwner;
