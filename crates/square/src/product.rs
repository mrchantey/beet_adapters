//! [`Square`], one location of a seller.
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// What one location sells, who is booked there and who works there, ie
/// `<Square account=$entity:shop location="L88917AVBK2S5" verbs=["orders"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Square>)]
pub struct Square {
	/// The [`SquareAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The [id](https://developer.squareup.com/docs/locations-api) of the
	/// location. What is of another is neither shown nor changed. The catalog
	/// and the customers are the seller's, whichever location is named.
	pub location: SmolStr,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `catalog`, `orders`, `payments`, `contacts`, `bookings`, `shifts` and
	/// `timesheets`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One location's part of the API, which [`Square`] lands for its own verb. The
/// contracts are reached by their handles.
#[derive(Debug, Clone, Component)]
pub struct SquareClient {
	pub(crate) api: ApiClient,
	pub(crate) location: SmolStr,
	/// Whether its money is not real.
	pub(crate) is_sandbox: bool,
}

impl Square {
	/// A guess, Square
	/// [publishing no limit](https://developer.squareup.com/docs/build-basics/general-considerations/handling-errors#rate-limit-errors).
	const PACE: Pace = Pace {
		at_once: 5,
		per_minute: 600,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Square {
	const ID: &'static str = "square";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	/// A personal access token has none: it may do anything.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let account = mount.vendor::<SquareAccount>()?;
		let api = mount
			.api(account.base()?, Audience::Account, SquareReader)?
			.with_header("square-version", SquareAccount::VERSION);
		let client = SquareClient {
			api: mount.paced(api, Self::PACE)?,
			location: self.location.clone(),
			is_sandbox: account.is_sandbox,
		};

		// 2. its contracts, and what Square has beside them
		mount.contract(Catalog::new(client.clone()))?;
		mount.contract(Orders::new(client.clone()))?;
		mount.contract(Payments::new(client.clone()))?;
		mount.contract(ContactBook::new(client.clone()))?;
		mount.contract(Bookings::new(client.clone()))?;
		mount.contract(Appointments::new(client.clone()))?;
		mount.contract(StaffClient::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(Verb::read::<SquareStock>("square/stock/:variant"));

		// 3. what brings its changes
		mount.feed(client.changed_catalog());
		for resource in SquareResource::TOLD {
			mount.feed(SquareFeed {
				client: client.clone(),
				resource,
			});
		}
		mount.hook(SquareHook {
			declared: account.hook_secret.map(|name| mount.secret(&name)),
			watched: self.watch.clone(),
			client,
		});
		OK
	}
}

impl ProductProvider for SquareClient {
	fn id(&self) -> &'static str { Square::ID }
	fn describe(&self) -> String { "square".into() }
}

/// One listing, asked for a page at a time.
#[derive(Clone)]
pub(crate) struct Listing {
	action: &'static str,
	path: String,
	query: ListingQuery,
}

#[derive(Clone)]
enum ListingQuery {
	Params(Vec<(&'static str, String)>),
	Body(Json),
}

impl Listing {
	/// One read by its parameters.
	pub fn get(action: &'static str, path: impl Into<String>) -> Self {
		Self {
			action,
			path: path.into(),
			query: ListingQuery::Params(Vec::new()),
		}
	}

	/// One read by a body, though it writes nothing.
	pub fn search(
		action: &'static str,
		path: impl Into<String>,
		body: Json,
	) -> Self {
		Self {
			action,
			path: path.into(),
			query: ListingQuery::Body(body),
		}
	}

	pub fn with(mut self, key: &'static str, value: impl ToString) -> Self {
		if let ListingQuery::Params(params) = &mut self.query {
			params.push((key, value.to_string()));
		}
		self
	}

	/// The page a cursor leads to, which Square answers only beside the query
	/// it was given for.
	fn request(&self, page: Option<&PageCursor>) -> Result<Request> {
		match &self.query {
			ListingQuery::Params(params) => params
				.iter()
				.map(|(key, value)| (*key, value.as_str()))
				.chain(page.map(|page| ("cursor", page.as_str())))
				.fold(Request::get(self.path.as_str()), |request, param| {
					request.with_param(param.0, param.1)
				})
				.xok(),
			ListingQuery::Body(body) => {
				let mut body = body.clone();
				if let Some(page) = page {
					body["cursor"] = page.as_str().into();
				}
				Request::post(self.path.as_str()).with_json_body(&body)
			}
		}
	}
}

impl SquareClient {
	pub(crate) fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Square::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Square refused as, `None` where it was no refusal.
	pub(crate) fn refusal(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	/// Whether a path may be made of `id`, being of the letters Square's own
	/// are.
	fn is_id(id: &str) -> bool {
		id.contains(|char| char != '.')
			&& id.chars().all(|char| {
				char.is_ascii_alphanumeric()
					|| matches!(char, '-' | '_' | ':' | '.')
			})
	}

	/// The path of the item `id` beneath `place`.
	pub(crate) fn path(action: &str, place: &str, id: &str) -> Result<String> {
		match Self::is_id(id) {
			true => format!("{place}/{id}").xok(),
			false => Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("`{id}` is no id of Square's"),
			)),
		}
	}

	pub(crate) async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<T>()
	}

	/// The item `id` beneath `place`, `None` where Square has none.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		place: &str,
		id: &str,
	) -> Result<Option<T>> {
		let Ok(path) = Self::path(action, place, id) else {
			return None.xok();
		};
		match self.read::<T>(action, Request::get(path)).await {
			Ok(found) => found.xsome().xok(),
			Err(err)
				if Self::refusal(&err) == Some(ApiFailureKind::NotFound) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	pub(crate) async fn page<T: DeserializeOwned>(
		&self,
		listing: &Listing,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		self.read::<WirePage<T>>(listing.action, listing.request(page)?)
			.await?
			.paged()
			.xok()
	}

	/// Every item of `listing`, to its last page.
	pub(crate) async fn all<T: DeserializeOwned>(
		&self,
		listing: &Listing,
	) -> Result<Vec<T>> {
		let mut items = Vec::new();
		let mut page = None;
		loop {
			let found = self.page::<T>(listing, page.as_ref()).await?;
			items.extend(found.items);
			if found.next.is_none() {
				return items.xok();
			}
			if found.next == page {
				bevybail!("Square's pages of `{}` never end", listing.path);
			}
			page = found.next;
		}
	}

	/// `item` without what was not given, `null` being for clearing.
	pub(crate) fn given(mut item: Json) -> Json {
		if let Some(fields) = item.as_object_mut() {
			fields.retain(|_, value| !value.is_null() && value != "");
		}
		item
	}

	/// Send `request` with `body` under `token`, so one whose reply is lost is
	/// [asked again](https://developer.squareup.com/docs/build-basics/common-api-patterns/idempotency)
	/// and happens once.
	pub(crate) async fn write<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		mut body: Json,
		token: &CallToken,
	) -> Result<T> {
		// Square does not say how long it keeps a key
		const KEPT: Duration = Duration::from_secs(60 * 60);
		body["idempotency_key"] = token.vendor_key().to_string().into();
		let until = Timestamp::now() + KEPT;
		self.api
			.send(action, request.with_json_body(&body)?, Resend::Keyed {
				until,
			})
			.await?
			.json::<T>()
	}

	/// Send a change that says the whole of what it writes, so that twice is as
	/// once: one whose reply is lost is asked again, and one whose answer will
	/// not read is known to have happened.
	pub(crate) async fn settle<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		let until = Timestamp::now() + Duration::from_secs(60);
		self.api
			.send(action, request, Resend::Keyed { until })
			.await?
			.json::<T>()
	}

	/// Whether `location` is this one, or not said.
	pub(crate) fn is_here(&self, location: Option<&SmolStr>) -> bool {
		location.is_none_or(|location| *location == self.location)
	}

	/// The [location](https://developer.squareup.com/reference/square/locations-api/retrieve-location)
	/// itself.
	pub(crate) async fn place(&self) -> Result<Place> {
		let action = "read location";
		let path = Self::path(action, "v2/locations", &self.location)?;
		self.read::<WireOne<WireLocation>>(action, Request::get(path))
			.await?
			.item
			.place()
	}
}
