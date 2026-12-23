//! [`Squarespace`], the store and the people of one site.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The catalog, orders, payments, contacts and mailing list of one site, ie
/// `<Squarespace account=$entity:site verbs=["orders"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Squarespace>)]
pub struct Squarespace {
	/// The [`SquarespaceAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `catalog`, `orders`, `payments` and `subscriptions`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, by default five minutes, and an hour for
	/// `subscriptions`, every contact being read.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// The Commerce APIs of one site, which [`Squarespace`] lands for its own verb.
/// The contracts are reached by their handles.
#[derive(Debug, Clone, Component)]
pub struct SquarespaceClient {
	pub(crate) api: ApiClient,
	pub(crate) account: VendorAccount,
}

impl Squarespace {
	/// What it is [allowed](https://developers.squarespace.com/commerce-apis/rate-limits),
	/// one past it being refused for a minute.
	const PACE: Pace = Pace {
		at_once: 5,
		per_minute: 300,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Squarespace {
	const ID: &'static str = "squarespace";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A key may do what was ticked as it was made, and nothing tells what.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let api = mount.api(
			SquarespaceAccount::base()?,
			Audience::Account,
			SquarespaceReader,
		)?;
		let client = SquarespaceClient {
			api: mount.paced(SquarespaceAccount::named(api), Self::PACE)?,
			account: mount.account()?.clone(),
		};

		// 2. its contracts, and what a store has beside them
		mount.contract(Catalog::new(client.clone()))?;
		mount.contract(Orders::new(client.clone()))?;
		mount.contract(Payments::new(client.clone()))?;
		mount.contract(ContactBook::new(client.clone()))?;
		mount.contract(NewsletterClient::new(client.clone()))?;
		mount.own(client.clone());
		mount
			.verb(Verb::read::<SquarespaceStock>("squarespace/stock/:variant"));

		// 3. what brings its changes, a webhook being refused to a key
		mount.feed(client.changed_products());
		mount.feed(client.changed_orders());
		mount.feed(client.changed_payments());
		mount.feed(client.changed_subscriptions());
		OK
	}
}

impl ProductProvider for SquarespaceClient {
	fn id(&self) -> &'static str { Squarespace::ID }
	fn describe(&self) -> String { "squarespace".into() }
}

/// One listing, asked for a page at a time.
#[derive(Debug, Clone)]
pub(crate) struct Listing {
	pub action: &'static str,
	path: &'static str,
	/// What the first page alone is asked with, a cursor holding it after.
	first: Vec<(&'static str, String)>,
}

impl Listing {
	pub fn new(action: &'static str, path: &'static str) -> Self {
		Self {
			action,
			path,
			first: Vec::new(),
		}
	}

	pub fn with(
		mut self,
		name: &'static str,
		value: impl Into<String>,
	) -> Self {
		self.first.push((name, value.into()));
		self
	}

	/// Those changed at or after `since` and before `until`, as near as the
	/// API says it, which is asked for
	/// [both or neither](https://developers.squarespace.com/commerce-apis/orders).
	/// What it answers is held to the range by whoever asks.
	pub fn changed(self, since: Timestamp, until: Timestamp) -> Self {
		let since = since - Duration::from_millis(1);
		self.with("modifiedAfter", since.format_iso8601())
			.with("modifiedBefore", until.format_iso8601())
	}

	/// Those changed since, or every one there is.
	pub fn changed_since(self, since: Option<Timestamp>) -> Self {
		match since {
			Some(since) => self.changed(since, SquarespaceClient::soon()),
			None => self,
		}
	}

	fn request(&self, page: Option<&PageCursor>) -> Request {
		let request = Request::get(self.path);
		match page {
			// a cursor is refused beside anything else
			Some(page) => request.with_param("cursor", page.as_str()),
			None => {
				self.first.iter().fold(request, |request, (name, value)| {
					request.with_param(name, value)
				})
			}
		}
	}
}

impl SquarespaceClient {
	/// A minute from now, which what the site's clock has changed is before.
	pub(crate) fn soon() -> Timestamp {
		Timestamp::now() + Duration::from_secs(60)
	}

	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}

	/// An error of this product's own kind, for what was never sent or not
	/// answered as it should be.
	pub(crate) fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Squarespace::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What the vendor said of a call that failed, `None` where it is no
	/// failure of its.
	pub(crate) fn refusal(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	pub(crate) fn unsupported(
		ability: impl Into<SmolStr>,
		tried: &'static str,
	) -> BevyError {
		Unsupported {
			product: Squarespace::ID,
			ability: ability.into(),
			tried,
		}
		.into()
	}

	/// Whether `id` may be one, a comma asking for several at once.
	pub(crate) fn is_id(id: &str) -> bool {
		!id.is_empty()
			&& id
				.chars()
				.all(|char| char.is_ascii_alphanumeric() || "-_".contains(char))
	}

	/// What is under `path` by its `id`, `None` where there is none.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
		id: &str,
	) -> Result<Option<T>> {
		if !Self::is_id(id) {
			return None.xok();
		}
		let request = Request::get(format!("{path}/{id}"));
		match self.api.send(action, request, Resend::Safe).await {
			Err(err)
				if Self::refusal(&err).is_some_and(|failure| {
					failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			answer => answer?.json::<T>()?.xsome().xok(),
		}
	}

	/// The one row a call that takes several ids answers for `id`.
	pub(crate) async fn find_row<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
		id: &str,
	) -> Result<Option<T>> {
		self.find::<WirePage<T>>(action, path, id)
			.await?
			.and_then(|page| page.rows)
			.and_then(|rows| rows.into_iter().next())
			.xok()
	}

	/// What a request that changes nothing answers.
	pub(crate) async fn read_page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		let answer = self
			.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WirePage<T>>()?;
		Paged {
			items: answer.rows.unwrap_or_default(),
			next: answer.pagination.unwrap_or_default().next(page).map_err(
				|err| {
					Self::failure(
						action,
						ApiFailureKind::Invalid,
						err.to_string(),
					)
				},
			)?,
		}
		.xok()
	}

	pub(crate) async fn page<T: DeserializeOwned>(
		&self,
		listing: &Listing,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		self.read_page(listing.action, listing.request(page), page)
			.await
	}

	/// Every page of `listing`, for one known to be short.
	pub(crate) async fn all<T: DeserializeOwned>(
		&self,
		listing: &Listing,
	) -> Result<Vec<T>> {
		let mut rows = Vec::new();
		let mut page = None;
		loop {
			let answer = self.page::<T>(listing, page.as_ref()).await?;
			rows.extend(answer.items);
			page = answer.next;
			if page.is_none() {
				return rows.xok();
			}
		}
	}
}
