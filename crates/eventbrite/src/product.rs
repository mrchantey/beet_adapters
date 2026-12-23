//! [`Eventbrite`], what one organization sells tickets to.
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// The events of one organization and who bought tickets to them, ie
/// `<Eventbrite account=$entity:host verbs=["ticketing"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Eventbrite>)]
pub struct Eventbrite {
	/// The [`EventbriteAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The organization by name or id, needed where the account is of several.
	#[reflect(default)]
	pub tenant: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `attendees` and `orders`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One organization's part of the API, which [`Eventbrite`] lands for its own
/// verbs. The contracts are reached by their handles.
#[derive(Clone, Component)]
pub struct EventbriteClient {
	pub(crate) api: ApiClient,
	pub(crate) account: VendorAccount,
	pub(crate) organization: TenantRef,
	/// Events known to be the organization's, which none ceases to be.
	owned: Arc<Mutex<HashSet<SmolStr>>>,
	/// What the last write said to read by, and when.
	waypoint: Arc<Mutex<Option<(SmolStr, Timestamp)>>>,
}

impl Eventbrite {
	/// Two thousand an hour are allowed, which a long listing may spend
	/// quickly, and past them is told apart from a moment's haste.
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 120,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Eventbrite {
	const ID: &'static str = "eventbrite";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.tenant.as_deref() }
	/// A token has none.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let api = mount.api(
			Url::parse(EventbriteAccount::BASE)?,
			Audience::Account,
			EventbriteReader,
		)?;
		let client = EventbriteClient {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
			organization: mount.tenant()?,
			owned: default(),
			waypoint: default(),
		};

		// 2. its contracts, and what Eventbrite has beside them
		mount.contract(TicketingClient::new(client.clone()))?;
		mount.contract(Orders::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(Verb::write::<EventbriteCreateEvent>(
			"eventbrite/create-event",
		));
		mount.verb(Verb::write::<EventbriteUpdateEvent>(
			"eventbrite/update-event",
		));
		mount.verb(Verb::write::<EventbriteCreateTicketType>(
			"eventbrite/create-ticket-type",
		));
		mount.verb(
			Verb::shared::<EventbritePublish>("eventbrite/publish/:event")
				.shows(EventbriteClient::describe_event),
		);
		mount.verb(
			Verb::shared::<EventbriteUnpublish>("eventbrite/unpublish/:event")
				.shows(EventbriteClient::describe_event),
		);
		mount.verb(
			Verb::shared::<EventbriteCancel>("eventbrite/cancel/:event")
				.and(VerbLabel::Permanent)
				.shows(EventbriteClient::describe_event),
		);

		// 3. what brings its changes
		mount.feed(client.changed_attendees());
		mount.feed(client.changed_orders());
		mount.hook(EventbriteHook(client));
		OK
	}
}

impl ProductProvider for EventbriteClient {
	fn id(&self) -> &'static str { Eventbrite::ID }
	fn describe(&self) -> String {
		format!("eventbrite {:?}", self.organization)
	}
}

impl EventbriteClient {
	/// Names a moment after a write, that a read sent with it is no older than,
	/// by [eventual consistency](https://www.eventbrite.com/platform/api#/introduction/eventual-consistency).
	pub(crate) const WAYPOINT: &'static str = "Eventbrite-API-Waypoint-Token";
	/// After which any read is as new.
	const WAYPOINT_LASTS: Duration = Duration::from_secs(5 * 60);

	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}

	/// An error of Eventbrite's own kind for what it was never asked.
	pub(crate) fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Eventbrite::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Eventbrite refused as, `None` where it was no refusal.
	pub(crate) fn refusal(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	/// Ask for `request`, seeing whatever this wrote before.
	pub(crate) async fn send(
		&self,
		action: &'static str,
		request: Request,
		resend: Resend,
	) -> Result<ApiResponse> {
		let held =
			|| self.waypoint.lock().unwrap_or_else(PoisonError::into_inner);
		let waypoint = held()
			.as_ref()
			.filter(|(_, kept)| Timestamp::now() < *kept + Self::WAYPOINT_LASTS)
			.map(|(token, _)| token.clone());
		let request = match waypoint {
			Some(token) => request.with_header_raw(Self::WAYPOINT, &token),
			None => request,
		};
		let answer = self.api.send(action, request, resend).await?;
		if let Some(token) = answer.parts.headers.first_raw(Self::WAYPOINT) {
			*held() = Some((token.into(), Timestamp::now()));
		}
		answer.xok()
	}

	/// Ask for `request`, a read, `None` for what is not there.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		match self.send(action, request, Resend::Safe).await {
			Ok(answer) => answer.json::<T>()?.xsome().xok(),
			Err(err)
				if Self::refusal(&err) == Some(ApiFailureKind::NotFound) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// The page of `request` that `cursor` names, which the answer calls
	/// `records`.
	pub(crate) async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		records: &'static str,
		request: Request,
		cursor: Option<PageCursor>,
	) -> Result<Paged<T>> {
		let request = WirePage::request(request, cursor.as_ref());
		let answer = self.send(action, request, Resend::Safe).await?;
		WirePage::read(records, &answer)
	}

	/// The address of `rest` beneath the organization.
	pub(crate) async fn path(&self, rest: &str) -> Result<String> {
		let id = self.organization.get().await?.id;
		match WireId::is_id(&id) {
			true => format!("organizations/{id}/{rest}/").xok(),
			false => bevybail!("Eventbrite has no organization `{id}`"),
		}
	}

	/// The event `event`, `None` for one of another organization, any public
	/// one being answered.
	pub(crate) async fn find_event(
		&self,
		action: &'static str,
		event: &str,
	) -> Result<Option<WireEvent>> {
		if !WireId::is_id(event) {
			return None.xok();
		}
		let organization = self.organization.get().await?.id;
		let request = Request::get(format!("events/{event}/"))
			.with_param("expand", "venue");
		let found = self
			.find::<WireEvent>(action, request)
			.await?
			.filter(|event| event.organization_id == organization);
		if found.is_some() {
			self.owned
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.insert(event.into());
		}
		found.xok()
	}

	/// Whether `event` is the organization's, asked once of each.
	pub(crate) async fn owns(
		&self,
		action: &'static str,
		event: &str,
	) -> Result<bool> {
		let is_known = self
			.owned
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.contains(event);
		match is_known {
			true => true.xok(),
			false => self.find_event(action, event).await?.is_some().xok(),
		}
	}

	/// As [`owns`](Self::owns), one that is not being an error.
	pub(crate) async fn own_event(
		&self,
		action: &'static str,
		event: &TicketedEventId,
	) -> Result {
		match self.owns(action, event.as_str()).await? {
			true => OK,
			false => Err(Self::no_event(action, event)),
		}
	}

	pub(crate) fn no_event(action: &str, event: &TicketedEventId) -> BevyError {
		Self::failure(
			action,
			ApiFailureKind::NotFound,
			format!("there is no event `{event}`"),
		)
	}
}
