//! [`TicketTailor`], what one box office sells tickets to.
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// The events of one box office, and who bought and holds tickets to them, ie
/// `<TicketTailor account=$entity:gardens verbs=["ticketing"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<TicketTailor>)]
pub struct TicketTailor {
	/// The [`TicketTailorAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `attendees` and `orders`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, half an hour by default, each poll reading every
	/// ticket or every order there is.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One box office's part of the API, which [`TicketTailor`] lands for its own
/// verbs. The contracts are reached by their handles.
#[derive(Clone, Component)]
pub struct TicketTailorClient {
	pub(crate) api: ApiClient,
	pub(crate) account: VendorAccount,
}

impl TicketTailor {
	/// Within the [5000 requests](https://developers.tickettailor.com/docs/intro#rate-limiting)
	/// of any half hour. How many may be asked at once is not told.
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 160,
		..Pace::UNLIMITED
	};
}

impl ProductTag for TicketTailor {
	const ID: &'static str = "ticket_tailor";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// None, a key having roles and nothing saying which each call needs.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let account = mount.vendor::<TicketTailorAccount>()?;
		let api = mount
			.api(
				Url::parse(TicketTailorAccount::BASE)?,
				Audience::Account,
				TicketTailorReader,
			)?
			.with_header("accept", "application/json");
		let client = TicketTailorClient {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
		};

		// 2. its contract, and what Ticket Tailor has beside it
		mount.contract(TicketingClient::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(Verb::write::<TicketTailorCheckIn>(
			"ticket_tailor/check-in/:attendee",
		));
		mount.verb(Verb::write::<TicketTailorCheckOut>(
			"ticket_tailor/check-out/:attendee",
		));
		mount.verb(
			Verb::money::<TicketTailorIssueTicket>(
				"ticket_tailor/issue-ticket",
			)
			.and(VerbLabel::Shared)
			.shows(TicketTailorIssueTicket::describe),
		);
		mount.verb(
			Verb::write::<TicketTailorVoidTicket>(
				"ticket_tailor/void-ticket/:attendee",
			)
			.and(VerbLabel::Permanent)
			.shows(TicketTailorVoidTicket::describe),
		);

		// 3. what brings its changes
		mount.feed(client.changed_attendees());
		mount.feed(client.changed_orders());
		mount.hook(TicketTailorHook {
			client,
			declared: account.hook_secret.map(|name| mount.secret(&name)),
		});
		OK
	}
}

impl ProductProvider for TicketTailorClient {
	fn id(&self) -> &'static str { TicketTailor::ID }
	fn describe(&self) -> String {
		format!("ticket_tailor {}", self.account.name())
	}
}

impl TicketTailorClient {
	/// The most a page may hold.
	const MOST: &'static str = "100";

	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}

	/// What a feed is of. The account's own name stands for the box office,
	/// which has no id to be read.
	pub(crate) fn scope(&self) -> FeedScope {
		FeedScope::Known(self.account.name().into())
	}

	/// An error of Ticket Tailor's own kind for what it was never asked, or
	/// did not say was wrong.
	pub(crate) fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: TicketTailor::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Ticket Tailor refused as, `None` where it was no refusal.
	pub(crate) fn refusal(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	/// The record `id` of the list at `path`, `None` where there is none.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
		id: &str,
	) -> Result<Option<T>> {
		if !WireId::is_one(id) {
			return None.xok();
		}
		let request = Request::get(format!("{path}/{id}"));
		match self.api.send(action, request, Resend::Safe).await {
			Ok(answer) => answer.json::<T>()?.xsome().xok(),
			Err(err)
				if Self::refusal(&err) == Some(ApiFailureKind::NotFound) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// The page of a list after `after`, `request` holding its filters, which
	/// no page says of the next.
	pub(crate) async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		after: Option<&str>,
	) -> Result<(Vec<T>, Option<SmolStr>)> {
		let request = request.with_param("limit", Self::MOST);
		let request = match after {
			Some(after) => request.with_param(WireLinks::AFTER, after),
			None => request,
		};
		let WirePage { data, links } = self
			.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WirePage<T>>()?;
		let next = links.after()?;
		if next.is_some() && next.as_deref() == after {
			return Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				"a page says it comes after itself",
			));
		}
		(data, next).xok()
	}

	/// Every page of a list.
	pub(crate) async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: impl Fn() -> Request,
	) -> Result<Vec<T>> {
		let mut items = Vec::new();
		let mut after = None::<SmolStr>;
		loop {
			let (page, next) =
				self.page(action, request(), after.as_deref()).await?;
			items.extend(page);
			match next {
				Some(next) => after = Some(next),
				None => return items.xok(),
			}
		}
	}

	/// Send `fields` as a form, which is how every write is read.
	pub(crate) async fn write<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: impl AsRef<str>,
		fields: &[(&str, &str)],
		resend: Resend,
	) -> Result<T> {
		let form = fields
			.iter()
			.fold(Request::get(""), |form, (name, value)| {
				form.with_param(name, value)
			})
			.query_string();
		let request = Request::post(path.as_ref())
			.with_body(form)
			.with_content_type(MediaType::FormUrlEncoded);
		self.api.send(action, request, resend).await?.json()
	}
}
