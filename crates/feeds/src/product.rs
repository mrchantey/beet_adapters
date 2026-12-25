//! [`Feeds`], the feeds a scene reads.
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use crate::source::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// News, blogs and podcasts by the address of their feeds, whichever of RSS,
/// Atom and JSON Feed each is written in.
///
/// ```bsx
/// <Feeds
/// 	feeds=[
/// 		{name:"news", url:"https://www.example.com/news.xml"},
/// 		{name:"members", secret:"MEMBERS_FEED"},
/// 	]
/// 	verbs=["feeds"]
/// 	watch=["feed-items"]
/// />
/// ```
///
/// Only the feeds named here are ever asked for, so whoever has its verbs, an
/// agent among them, can have this runtime fetch no other address.
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[component(on_insert = ProductMount::on_insert::<Feeds>)]
pub struct Feeds {
	pub feeds: Vec<NamedFeed>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `feed-items`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, by default an hour or what each feed suggests.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// A feed, and what the scene calls it: one of `url` and `secret`.
#[derive(Debug, Default, Clone, PartialEq, Reflect)]
#[reflect(Default)]
pub struct NamedFeed {
	/// Lowercase letters, digits and `-`, which begins the id of each of its
	/// items.
	pub name: SmolStr,
	/// Its address, where anyone may have it.
	#[reflect(default)]
	pub url: Option<SmolStr>,
	/// The name of the secret holding its address, for one that whoever has it
	/// may read, ie a member's own.
	#[reflect(default)]
	pub secret: Option<SmolStr>,
}

impl NamedFeed {
	/// Where it is.
	///
	/// # Errors
	/// Errors where the scene misspelled it.
	fn address(
		&self,
		secret_of: impl Fn(&str) -> StoredSecret,
	) -> Result<FeedAddress> {
		let name = &self.name;
		let is_name = !name.is_empty()
			&& name.chars().all(|ch| {
				ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-'
			});
		if !is_name {
			bevybail!(
				"`{name}` is no name of a feed: one is lowercase letters, \
				 digits and `-`"
			);
		}
		match (&self.url, &self.secret) {
			(Some(url), None) => Url::parse_absolute(url)
				.ok()
				.filter(|url| url.scheme().is_http())
				.map(FeedAddress::Public)
				.ok_or_else(|| {
					bevyhow!(
						"the feed `{name}` is at `{url}`, which is no http url"
					)
				}),
			(None, Some(secret)) => FeedAddress::Secret(SecretAddress::new(
				secret_of(secret),
				format!("copy the address of the feed `{name}`"),
			))
			.xok(),
			_ => bevybail!("the feed `{name}` wants one of `url` and `secret`"),
		}
	}
}

impl Feeds {
	/// Each feed and where it is.
	///
	/// # Errors
	/// Errors where there is none, or the scene misspelled one.
	fn addresses(
		&self,
		secret_of: impl Fn(&str) -> StoredSecret,
	) -> Result<Vec<(SmolStr, FeedAddress)>> {
		if self.feeds.is_empty() {
			bevybail!(
				"`<Feeds/>` names no feeds, ie \
				 feeds=[{{name:\"news\", url:\"https://www.example.com/news.xml\"}}]"
			);
		}
		let mut addresses = Vec::<(SmolStr, FeedAddress)>::new();
		for feed in &self.feeds {
			if addresses.iter().any(|(name, _)| *name == feed.name) {
				bevybail!("two feeds are named `{}`", feed.name);
			}
			addresses.push((feed.name.clone(), feed.address(&secret_of)?));
		}
		addresses.xok()
	}
}

impl ProductTag for Feeds {
	const ID: &'static str = "feeds";
	fn source(&self) -> ProductSource { ProductSource::Address }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. each feed at its address
		let api = mount.transported(ApiClient::new(
			Self::ID,
			Url::default(),
			Arc::new(FeedAuth),
			FeedReply,
		))?;
		let sources = self
			.addresses(|name| mount.secret(name))?
			.into_iter()
			.map(|(name, address)| FeedSource {
				name,
				address,
				api: api.clone(),
			})
			.collect::<Vec<_>>();

		// 2. its verbs
		mount.own(FeedReader::new(sources.clone()));
		mount.verb(Verb::read::<FeedsList>("feeds/list"));
		mount.verb(Verb::read::<FeedsItems>("feeds/items/:feed"));
		mount.verb(Verb::read::<FeedsItem>("feeds/item/:item"));

		// 3. what brings its changes
		for source in &sources {
			mount.feed(FeedItems::new(source.clone()));
		}
		mount.hook(FeedsHook::new(sources));
		OK
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn refuses_a_feed_misspelled() {
		let named =
			|name: &str, url: Option<&str>, secret: Option<&str>| NamedFeed {
				name: name.into(),
				url: url.map(SmolStr::new),
				secret: secret.map(SmolStr::new),
			};
		let news = "https://www.example.com/news.xml";
		let secret_of = |name: &str| {
			StoredSecret::new(
				SecretStore::new(MemorySecretStore::default()),
				SecretRef::new(name),
			)
		};
		let addresses = |feeds: Vec<NamedFeed>| {
			Feeds { feeds, ..default() }.addresses(secret_of)
		};
		for (feeds, said) in [
			(vec![], "names no feeds"),
			(
				vec![
					named("news", Some(news), None),
					named("news", None, Some("NEWS")),
				],
				"two feeds are named `news`",
			),
			(vec![named("news", None, None)], "one of `url` and `secret`"),
			(
				vec![named("news", Some(news), Some("NEWS"))],
				"one of `url` and `secret`",
			),
			(vec![named("a:b", Some(news), None)], "`a:b` is no name"),
			(vec![named("", Some(news), None)], "`` is no name"),
			(
				vec![named("news", Some("ftp://example.com/a"), None)],
				"no http url",
			),
		] {
			addresses(feeds)
				.unwrap_err()
				.to_string()
				.xpect_contains(said);
		}
		addresses(vec![
			named("news", Some(news), None),
			named("members-2", None, Some("MEMBERS")),
		])
		.unwrap()
		.len()
		.xpect_eq(2);
	}
}
