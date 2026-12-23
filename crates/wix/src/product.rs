//! [`Wix`], what one site publishes, asks and sells.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;

/// The blog, forms, store and contacts of one site, ie
/// `<Wix account=$entity:site verbs=["orders"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Wix>)]
pub struct Wix {
	/// The [`WixAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `articles`, `form-responses`, `catalog`, `orders`, `payments` and
	/// `contacts`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
	/// The id of the site's member an article made here is by, for a site whose
	/// blog will not take one without.
	#[reflect(default)]
	pub author: Option<SmolStr>,
}

/// The APIs of one site, reached by the handles [`Wix`] lands.
#[derive(Debug, Clone)]
pub(crate) struct WixClient {
	pub api: ApiClient,
	/// Where a file goes, at an address made for it alone and with no key.
	pub uploads: ApiClient,
	pub account: VendorAccount,
	/// [`Wix::author`].
	pub author: Option<SmolStr>,
}

impl Wix {
	/// What one site is
	/// [allowed](https://dev.wix.com/docs/api-reference/crm/members-contacts/contacts/contacts-v5/introduction),
	/// one past it being refused for a minute.
	const PACE: Pace = Pace {
		at_once: 5,
		per_minute: 200,
		..Pace::UNLIMITED
	};

	/// Where a file is
	/// [sent](https://dev.wix.com/docs/api-reference/assets/media/media-manager/files/generate-file-upload-url).
	const UPLOADS: &'static str = "https://upload.wixmp.com";
}

impl ProductTag for Wix {
	const ID: &'static str = "wix";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A key may do what was ticked as it was made, and nothing tells what.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the client everything here is asked through, and the one a file
		// is sent by
		let api =
			mount.api(WixAccount::base()?, Audience::Account, WixReader)?;
		let api = mount.vendor::<WixAccount>()?.sited(api);
		let client = WixClient {
			api: mount.paced(api, Self::PACE)?,
			uploads: mount.open_api(Url::parse(Self::UPLOADS)?, WixReader)?,
			account: mount.account()?.clone(),
			author: WireText::read(self.author.clone()),
		};

		// 2. its contracts
		mount.contract(ArticleSite::new(client.clone()))?;
		mount.contract(Forms::new(client.clone()))?;
		mount.contract(Catalog::new(client.clone()))?;
		mount.contract(Orders::new(client.clone()))?;
		mount.contract(Payments::new(client.clone()))?;
		mount.contract(ContactBook::new(client.clone()))?;

		// 3. what brings its changes, a webhook wanting an app of its own
		mount.feed(client.changed_articles());
		mount.feed(client.changed_responses());
		mount.feed(client.changed_products());
		mount.feed(client.changed_orders());
		mount.feed(client.changed_payments());
		mount.feed(client.changed_contacts());
		OK
	}
}

impl ProductProvider for WixClient {
	fn id(&self) -> &'static str { Wix::ID }
	fn describe(&self) -> String { "wix".into() }
}

/// One listing, asked for a page at a time by the
/// [query language](https://dev.wix.com/docs/api-reference/articles/work-with-wix-apis/data-retrieval/about-the-wix-api-query-language)
/// most of the APIs share.
#[derive(Debug, Clone)]
pub(crate) struct Listing {
	pub action: &'static str,
	path: &'static str,
	/// What the query itself is under, ie `query`.
	within: &'static str,
	filter: Json,
	/// The one field it is in the order of.
	sort: &'static str,
	/// How many rows a page holds.
	size: usize,
	/// What goes beside the query on every page.
	beside: Json,
	/// What goes beside it on the first alone, a cursor holding it after.
	beside_first: Json,
}

impl Listing {
	/// The most rows most of the APIs give at once.
	const MOST: usize = 100;

	pub fn new(
		action: &'static str,
		path: &'static str,
		sort: &'static str,
	) -> Self {
		Self {
			action,
			path,
			sort,
			within: "query",
			filter: json!({}),
			size: Self::MOST,
			beside: json!({}),
			beside_first: json!({}),
		}
	}

	/// One whose query is called something else, ie `search`.
	pub fn within(mut self, name: &'static str) -> Self {
		self.within = name;
		self
	}

	pub fn sized(mut self, size: usize) -> Self {
		self.size = size;
		self
	}

	/// Only those whose `field` is `value`, or is as the operators in it say.
	pub fn matching(
		mut self,
		field: &'static str,
		value: impl Into<Json>,
	) -> Self {
		self.filter[field] = value.into();
		self
	}

	pub fn since(self, field: &'static str, since: Option<Timestamp>) -> Self {
		match since {
			Some(since) => {
				self.matching(field, json!({ "$gte": since.format_iso8601() }))
			}
			None => self,
		}
	}

	pub fn with(mut self, name: &'static str, value: impl Into<Json>) -> Self {
		self.beside[name] = value.into();
		self
	}

	pub fn with_first(
		mut self,
		name: &'static str,
		value: impl Into<Json>,
	) -> Self {
		self.beside_first[name] = value.into();
		self
	}

	fn request(&self, page: Option<&PageCursor>) -> Result<Request> {
		let mut paging = json!({ "limit": self.size });
		let mut body = self.beside.clone();
		body[self.within] = match page {
			// a cursor holds what the first page was asked for
			Some(page) => {
				paging["cursor"] = page.as_str().into();
				json!({ "cursorPaging": paging })
			}
			None => {
				if let (Json::Object(body), Json::Object(first)) =
					(&mut body, self.beside_first.clone())
				{
					body.extend(first);
				}
				json!({
					"filter": self.filter,
					"sort": [{ "fieldName": self.sort, "order": "ASC" }],
					"cursorPaging": paging,
				})
			}
		};
		Request::post(self.path).with_json_body(&body)
	}
}

impl WixClient {
	/// Shared with a feed, which answers as its product does.
	pub fn shared(&self) -> Arc<dyn ProductProvider> { Arc::new(self.clone()) }

	/// An error of this product's own kind, for what was never sent or not
	/// answered as it should be.
	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Wix::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What the vendor said of a call that failed, `None` where it is no
	/// failure of its.
	pub fn refusal(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	pub fn unsupported(ability: &str, tried: &'static str) -> BevyError {
		Unsupported {
			product: Wix::ID,
			ability: ability.into(),
			tried,
		}
		.into()
	}

	/// What `answer` holds, `None` where there is no such thing.
	pub fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Err(err)
				if Self::refusal(&err).is_some_and(|failure| {
					failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			answer => answer.map(Some),
		}
	}

	/// The id of something under a path.
	///
	/// # Errors
	/// Errors with [`NotFound`](ApiFailureKind::NotFound) for what can be none
	/// of Wix's, which would lead the request elsewhere.
	pub fn checked_id<'a>(action: &str, id: &'a str) -> Result<&'a str> {
		let is_id = !id.is_empty()
			&& id.chars().all(|char| {
				char.is_ascii_alphanumeric() || "-_".contains(char)
			});
		match is_id {
			true => id.xok(),
			false => Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("`{id}` is no id of Wix's"),
			)),
		}
	}

	/// What is under `path` by its `id`, `None` where there is none.
	pub async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
		id: &str,
		params: &[(&str, &str)],
	) -> Result<Option<T>> {
		let Some(id) = Self::found(Self::checked_id(action, id))? else {
			return None.xok();
		};
		let request = params.iter().fold(
			Request::get(format!("{path}/{id}")),
			|request, (name, value)| request.with_param(name, value),
		);
		Self::found(self.api.send(action, request, Resend::Safe).await)?
			.map(|answer| answer.json::<T>())
			.transpose()
	}

	/// What a request that changes nothing answers.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	pub async fn page<T: DeserializeOwned>(
		&self,
		listing: &Listing,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		let answer = self
			.read::<WirePage<T>>(listing.action, listing.request(page)?)
			.await?;
		let next = answer
			.paging
			.unwrap_or_default()
			.next(answer.rows.as_ref().is_none_or(Vec::is_empty), page)
			.map_err(|err| {
				Self::failure(
					listing.action,
					ApiFailureKind::Invalid,
					err.to_string(),
				)
			})?;
		Paged {
			items: answer.rows.unwrap_or_default(),
			next,
		}
		.xok()
	}

	/// For a write that twice is as once, though whether it was done is told by
	/// its answer alone.
	pub fn repeatable() -> Resend {
		/// Longer than any one call is asked again for.
		const REPEATABLE: Duration = Duration::from_secs(60);
		Resend::Keyed {
			until: Timestamp::now() + REPEATABLE,
		}
	}
}
