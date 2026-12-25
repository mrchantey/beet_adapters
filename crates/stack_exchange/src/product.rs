//! [`StackExchange`], one site as an account uses it.
use crate::client::*;
use crate::feeds::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// One site of the Stack Exchange network as an account uses it, ie
/// `<StackExchange account=$entity:stack site="stackoverflow"/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<StackExchange>)]
pub struct StackExchange {
	/// The [`StackExchangeAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The site, as its address begins, ie `stackoverflow` or `askubuntu`.
	pub site: SmolStr,
	/// The tags whose questions to watch, each entry apart, ie `rust`. One with
	/// several parted by `;`, ie `rust;bevy`, is of questions with them all.
	#[reflect(default)]
	pub tags: Vec<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `questions`, of each of [`Self::tags`], and `inbox`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default and one at least.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl StackExchange {
	/// Below the 30 a second past which
	/// [an address is cut off](https://api.stackexchange.com/docs/throttle).
	const PACE: Pace = Pace {
		per_second: 10,
		..Pace::UNLIMITED
	};
	/// "No more than once a minute" for the
	/// [same request](https://api.stackexchange.com/docs/throttle).
	const LEAST: Duration = Duration::from_secs(60);
	/// The most tags a question is
	/// [asked for by](https://api.stackexchange.com/docs/questions).
	const MOST_TAGS: usize = 5;

	/// # Errors
	/// Errors with what Stack Exchange would cut off or refuse.
	fn check(&self) -> Result {
		if self.every.is_some_and(|every| every < Self::LEAST) {
			bevybail!(
				"Stack Exchange is asked the same no more than once a minute"
			);
		}
		let is_long =
			|tags: &&SmolStr| tags.split(';').count() > Self::MOST_TAGS;
		match self.tags.iter().find(is_long) {
			Some(tags) => {
				bevybail!("`{tags}` is more than {} tags", Self::MOST_TAGS)
			}
			None => OK,
		}
	}
}

impl ProductTag for StackExchange {
	const ID: &'static str = "stack_exchange";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn scopes() -> Vec<ScopeNeed> {
		[
			("stack_exchange/ask", "write_access"),
			("stack_exchange/answer", "write_access"),
			("stack_exchange/comment", "write_access"),
			("stack_exchange/accept", "write_access"),
			("stack_exchange/remove", "write_access"),
			("stack_exchange/inbox", "read_inbox"),
			("watch/inbox", "read_inbox"),
		]
		.into_iter()
		.map(|(used_by, scope)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scope)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		self.check()?;

		// 1. the one client everything here is asked through
		let account = mount.vendor::<StackExchangeAccount>()?;
		let api = mount.api(
			Url::parse(StackExchangeAccount::BASE)?,
			Audience::Account,
			StackExchangeReader,
		)?;
		let client = StackExchangeClient {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
			key: account.key.clone(),
			site: self.site.clone(),
			pauses: default(),
		};

		// 2. its verbs
		mount.own(client.clone());
		for verb in [
			Verb::read::<StackExchangeSearchQuestions>("stack_exchange/search"),
			Verb::read::<StackExchangeReadQuestion>("stack_exchange/question"),
			Verb::read::<StackExchangePosts>("stack_exchange/posts"),
			Verb::read::<StackExchangeInbox>("stack_exchange/inbox"),
			Verb::shared::<StackExchangeAsk>("stack_exchange/ask")
				.shows(StackExchangeAsk::describe),
			Verb::shared::<StackExchangeReply>("stack_exchange/answer")
				.shows(StackExchangeReply::describe),
			Verb::shared::<StackExchangeCreateComment>(
				"stack_exchange/comment",
			)
			.shows(StackExchangeCreateComment::describe),
			Verb::shared::<StackExchangeAccept>("stack_exchange/accept")
				.shows(StackExchangeAccept::describe),
			Verb::shared::<StackExchangeRemove>("stack_exchange/remove")
				.and(VerbLabel::Permanent)
				.shows(StackExchangeRemove::describe),
		] {
			mount.verb(verb);
		}

		// 3. what brings its changes
		for tags in &self.tags {
			mount.feed(StackExchangeFeed::questions(
				client.clone(),
				tags.clone(),
			));
		}
		mount.feed(StackExchangeFeed::inbox(client));
		OK
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn checks_what_it_is_told() {
		let check = |tags: &str, every: u64| {
			StackExchange {
				account: Entity::PLACEHOLDER,
				site: "stackoverflow".into(),
				tags: vec!["rust".into(), tags.into()],
				verbs: default(),
				watch: default(),
				every: Some(Duration::from_secs(every)),
			}
			.check()
			.map_err(|err| err.to_string())
		};
		check("a;b;c;d;e", 60).xpect_ok();
		check("a;b;c;d;e", 59)
			.unwrap_err()
			.xpect_contains("once a minute");
		check("a;b;c;d;e;f", 60)
			.unwrap_err()
			.xpect_contains("`a;b;c;d;e;f` is more than 5 tags");
	}
}
