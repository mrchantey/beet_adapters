//! [`GoogleChat`], the tag.
use super::api::*;
use super::feed::*;
use super::threads::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The spaces and direct messages of a [`GoogleAccount`], read and written in
/// as that person, on [`VendorThreads`].
///
/// ```bsx
/// <GoogleChat account=$entity:office
/// 	verbs=["vendor-threads", "vendor-threads/send"] watch=["posts"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleChat>)]
pub struct GoogleChat {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `posts` for what is said to the person.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask what was said, a minute by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl GoogleChat {
	const MESSAGES: &'static str =
		"https://www.googleapis.com/auth/chat.messages";
	const MESSAGES_READONLY: &'static str =
		"https://www.googleapis.com/auth/chat.messages.readonly";
	const MESSAGES_CREATE: &'static str =
		"https://www.googleapis.com/auth/chat.messages.create";
	const SPACES: &'static str = "https://www.googleapis.com/auth/chat.spaces";
	const SPACES_READONLY: &'static str =
		"https://www.googleapis.com/auth/chat.spaces.readonly";
	const SPACES_CREATE: &'static str =
		"https://www.googleapis.com/auth/chat.spaces.create";
	const MEMBERSHIPS: &'static str =
		"https://www.googleapis.com/auth/chat.memberships";
	const MEMBERSHIPS_READONLY: &'static str =
		"https://www.googleapis.com/auth/chat.memberships.readonly";
	const READ_STATE: &'static str =
		"https://www.googleapis.com/auth/chat.users.readstate";
}

impl ProductTag for GoogleChat {
	const ID: &'static str = "google_chat";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the discovery document lists them for each method.
	fn scopes() -> Vec<ScopeNeed> {
		let read: &[&[&str]] = &[&[Self::MESSAGES_READONLY], &[Self::MESSAGES]];
		let revise: &[&[&str]] = &[&[Self::MESSAGES]];
		[
			// a direct one goes by who is in it
			("vendor-threads/list", &[
				&[Self::SPACES_READONLY, Self::MEMBERSHIPS_READONLY]
					as &[&str],
				&[Self::SPACES_READONLY, Self::MEMBERSHIPS],
				&[Self::SPACES, Self::MEMBERSHIPS_READONLY],
				&[Self::SPACES, Self::MEMBERSHIPS],
			] as &[&[&str]]),
			("vendor-threads/history", read),
			("vendor-threads/file", read),
			("vendor-threads/actors", &[
				&[Self::MEMBERSHIPS_READONLY],
				&[Self::MEMBERSHIPS],
			]),
			// one that quotes reads what it quotes
			("vendor-threads/send", &[
				&[Self::MESSAGES_CREATE, Self::MESSAGES_READONLY] as &[&str],
				&[Self::MESSAGES],
			]),
			("vendor-threads/edit", revise),
			("vendor-threads/delete", revise),
			("vendor-threads/open", &[&[Self::SPACES_CREATE], &[
				Self::SPACES,
			]]),
			// up to when a message was made, which is read
			("vendor-threads/mark-read", &[
				&[Self::READ_STATE, Self::MESSAGES_READONLY],
				&[Self::READ_STATE, Self::MESSAGES],
			]),
			("watch/posts", &[
				&[Self::SPACES_READONLY, Self::MESSAGES_READONLY],
				&[Self::SPACES_READONLY, Self::MESSAGES],
				&[Self::SPACES, Self::MESSAGES_READONLY],
				&[Self::SPACES, Self::MESSAGES],
			]),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|set| set.iter().copied().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<GoogleAccount>()?;
		let api = mount.api(
			Url::parse("https://chat.googleapis.com/")?,
			Audience::Account,
			GoogleReader,
		)?;
		let person = mount.api(
			Url::parse("https://www.googleapis.com/")?,
			Audience::Account,
			GoogleReader,
		)?;
		// under the 15 a second one space is read
		// (<https://developers.google.com/workspace/chat/limits>)
		let api = mount.paced(api, Pace {
			at_once: 10,
			per_minute: 600,
			..Pace::UNLIMITED
		})?;
		let api = ChatApi::new(api, person, mount.account()?.name());
		mount.feed(ChatPosts::new(api.clone()));
		mount.contract(VendorThreads::new(ChatThreads { api }))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A quote names the version of the message it quotes, which
	/// `chat.messages.create` alone does not read
	/// (<https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces.messages/get>).
	#[beet::test]
	fn a_send_may_read_what_it_quotes() {
		let send = GoogleChat::scopes()
			.into_iter()
			.find(|need| need.used_by == "vendor-threads/send")
			.unwrap();
		ScopeNeed::union([&send]).xpect_eq(ScopeSet::from_iter([
			GoogleChat::MESSAGES_CREATE,
			GoogleChat::MESSAGES_READONLY,
		]));
	}
}
