//! [`Humanitix`], what one host sells tickets to.
use crate::hook::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use std::sync::Arc;

/// The events of one host in one market, and who bought tickets to them, ie
/// `<Humanitix account=$entity:host verbs=["ticketing"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Humanitix>)]
pub struct Humanitix {
	/// The [`HumanitixAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The market to read, a country's two letters or `DE` for the EU's, the
	/// account's own by default. A host selling in two declares a tag for
	/// each, since a list answers one.
	#[reflect(default)]
	pub market: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `attendees` and `orders`.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, fifteen minutes by default, each poll asking of every
	/// event.
	#[reflect(default)]
	pub every: Option<Duration>,
}

/// One host's part of the API, which [`Humanitix`] lands for its own verbs. The
/// contracts are reached by their handles.
#[derive(Clone, Component)]
pub struct HumanitixClient {
	pub(crate) api: ApiClient,
	pub(crate) account: VendorAccount,
	market: Option<SmolStr>,
}

impl Humanitix {
	/// What an account is
	/// [allowed](https://developer.humanitix.com/guides/overview.md), however
	/// many keys it has.
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 200,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Humanitix {
	const ID: &'static str = "humanitix";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	fn scopes() -> Vec<ScopeNeed> {
		[
			("ticketing/events", "events:read"),
			("ticketing/event", "events:read"),
			("ticketing/ticket-types", "events:read"),
			("ticketing/orders", "orders:read"),
			("ticketing/order", "orders:read"),
			("ticketing/attendees", "tickets:read"),
			("ticketing/attendee", "tickets:read"),
			("ticketing/attendance", "tickets:read"),
			("orders/list", "events:read orders:read"),
			("orders/get", "orders:read"),
			("humanitix/check-in", "tickets:read tickets:checkin"),
			("humanitix/check-out", "tickets:read tickets:checkin"),
			("humanitix/transfer", "tickets:read tickets:transfer"),
			("watch/attendees", "events:read tickets:read"),
			("watch/orders", "events:read orders:read"),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. the one client everything here is asked through
		let account = mount.vendor::<HumanitixAccount>()?;
		let api = mount.api(
			Url::parse(HumanitixAccount::BASE)?,
			Audience::Account,
			HumanitixReader,
		)?;
		let client = HumanitixClient {
			api: mount.paced(api, Self::PACE)?,
			account: mount.account()?.clone(),
			market: self
				.market
				.as_deref()
				.map(HumanitixClient::parse_market)
				.transpose()?,
		};

		// 2. its contracts, and what Humanitix has beside them
		mount.contract(TicketingClient::new(client.clone()))?;
		mount.contract(Orders::new(client.clone()))?;
		mount.own(client.clone());
		mount.verb(Verb::write::<HumanitixCheckIn>(
			"humanitix/check-in/:attendee",
		));
		mount.verb(Verb::write::<HumanitixCheckOut>(
			"humanitix/check-out/:attendee",
		));
		mount.verb(
			Verb::shared::<HumanitixTransfer>("humanitix/transfer")
				.and(VerbLabel::Permanent)
				.shows(HumanitixTransfer::describe),
		);

		// 3. what brings its changes
		mount.feed(client.changed_attendees());
		mount.feed(client.changed_orders());
		mount.hook(HumanitixHook {
			client,
			declared: account.hook_secret.map(|name| mount.secret(&name)),
		});
		OK
	}
}

impl ProductProvider for HumanitixClient {
	fn id(&self) -> &'static str { Humanitix::ID }
	fn describe(&self) -> String {
		match &self.market {
			Some(market) => {
				format!("humanitix {} in {market}", self.account.name())
			}
			None => format!("humanitix {}", self.account.name()),
		}
	}
}

/// A page of what an event has, or of the events themselves.
pub(crate) struct WirePage<T> {
	pub items: Vec<T>,
	pub has_more: bool,
}

impl HumanitixClient {
	/// The most a page may hold.
	pub(crate) const MOST: usize = 100;

	/// Shared with a feed, which answers as its product does.
	pub(crate) fn shared(&self) -> Arc<dyn ProductProvider> {
		Arc::new(self.clone())
	}

	fn parse_market(market: &str) -> Result<SmolStr> {
		let is_market = market.len() == 2
			&& market.chars().all(|char| char.is_ascii_alphabetic());
		match is_market {
			true => SmolStr::from(market.to_ascii_uppercase()).xok(),
			false => bevybail!(
				"`{market}` is no market of Humanitix's, ie `AU`, a country's \
				 two letters"
			),
		}
	}

	/// What this feed is of, one market being kept apart from another. The
	/// account's own name stands for it, since nothing says whose a key is.
	pub(crate) fn scope(&self) -> FeedScope {
		let account = self.account.name();
		FeedScope::Known(match &self.market {
			Some(market) => format!("{account}/{market}").into(),
			None => account.into(),
		})
	}

	/// An error of Humanitix's own kind for what it was never asked.
	pub(crate) fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Humanitix::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// What Humanitix refused as, `None` where it was no refusal.
	pub(crate) fn refusal(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	/// `request` of the market this reads.
	pub(crate) fn within_market(&self, request: Request) -> Request {
		match &self.market {
			Some(market) => request.with_param("overrideLocation", market),
			None => request,
		}
	}

	/// Ask for `request`, a read, `None` for what is not there.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		let request = self.within_market(request);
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

	/// The page `number` of what is at `path`, `size` at once, which the answer
	/// calls `records`.
	pub(crate) async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
		records: &'static str,
		since: Option<Timestamp>,
		number: usize,
		size: usize,
	) -> Result<WirePage<T>> {
		let request = Request::get(path)
			.with_param("page", &number.to_string())
			.with_param("pageSize", &size.to_string());
		let request = match since {
			Some(since) => request.with_param("since", &since.format_iso8601()),
			None => request,
		};
		let request = self.within_market(request);
		let mut answer = self
			.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<Json>()?;
		// how many it says a page of it holds, whatever was asked
		let held_at_once = answer["pageSize"].as_u64().unwrap_or(size as u64);
		let (Some(total), Some(held)) =
			(answer["total"].as_u64(), answer.get_mut(records))
		else {
			return Err(Self::failure(
				action,
				ApiFailureKind::Invalid,
				format!("the answer holds no page of `{records}`"),
			));
		};
		let items =
			serde_json::from_value::<Vec<T>>(held.take()).map_err(|err| {
				Self::failure(action, ApiFailureKind::Invalid, err.to_string())
			})?;
		WirePage {
			items,
			has_more: number as u64 * held_at_once < total,
		}
		.xok()
	}

	/// What `cursor` numbers, the first page where there is none.
	pub(crate) fn number(cursor: Option<&PageCursor>) -> Result<usize> {
		match cursor {
			Some(cursor) => cursor.as_str().parse::<usize>()?.xok(),
			None => 1.xok(),
		}
	}

	/// The page of one event's `records` that `cursor` numbers.
	pub(crate) async fn of_event<T: DeserializeOwned>(
		&self,
		action: &'static str,
		event: &TicketedEventId,
		records: &'static str,
		since: Option<Timestamp>,
		cursor: Option<PageCursor>,
	) -> Result<Paged<T>> {
		if !EventPart::is_id(event.as_str()) {
			return Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no event `{event}`"),
			));
		}
		let number = Self::number(cursor.as_ref())?;
		let path = format!("events/{event}/{records}");
		let page = self
			.page(action, &path, records, since, number, Self::MOST)
			.await?;
		Paged {
			items: page.items,
			next: page
				.has_more
				.then(|| PageCursor::new((number + 1).to_string())),
		}
		.xok()
	}

	/// Every event's `records` changed since, several events at a time, each
	/// with its event's id. Humanitix lists neither orders nor tickets but
	/// under the event they are of.
	pub(crate) async fn of_every_event<T: 'static + Send + DeserializeOwned>(
		&self,
		action: &'static str,
		records: &'static str,
		since: Option<Timestamp>,
		cursor: Option<PageCursor>,
	) -> Result<Paged<(SmolStr, T)>> {
		#[derive(Deserialize)]
		struct WireId {
			#[serde(rename = "_id")]
			id: SmolStr,
		}
		// 1. some events, those of the last page still with more to give, or
		// the next few
		let mut walk = EventWalk::parse(cursor.as_ref())?;
		let mut has_more = true;
		if walk.events.is_empty() {
			let page = self
				.page::<WireId>(
					"list events",
					"events",
					"events",
					None,
					walk.group,
					EventWalk::AT_ONCE,
				)
				.await?;
			walk.events =
				page.items.into_iter().map(|event| event.id).collect();
			has_more = page.has_more;
		}
		// 2. a page of each
		let pages = walk.events.iter().map(|event| {
			let path = format!("events/{event}/{records}");
			async move {
				let page = self.page::<T>(
					action,
					&path,
					records,
					since,
					walk.page,
					Self::MOST,
				);
				match page.await {
					// one removed since it was listed
					Err(err)
						if Self::refusal(&err)
							== Some(ApiFailureKind::NotFound) =>
					{
						None.xok()
					}
					page => page.map(|page| Some((event.clone(), page))),
				}
			}
		});
		let pages = async_ext::try_join_all_bounded(4, pages).await?;
		// 3. and where to go on from
		let mut items = Vec::new();
		let mut unread = Vec::new();
		for (event, page) in pages.into_iter().flatten() {
			if page.has_more {
				unread.push(event.clone());
			}
			items.extend(
				page.items.into_iter().map(|item| (event.clone(), item)),
			);
		}
		let next = match unread.is_empty() {
			false => Some(EventWalk {
				page: walk.page + 1,
				events: unread,
				..walk
			}),
			true if has_more => Some(EventWalk {
				group: walk.group + 1,
				page: 1,
				events: Vec::new(),
			}),
			true => None,
		};
		Paged {
			items,
			next: next.map(|walk| walk.cursor()),
		}
		.xok()
	}
}

/// How far a reading of every event has come.
#[derive(Debug, Clone, PartialEq)]
struct EventWalk {
	/// Which few events.
	group: usize,
	/// Which page of what each has.
	page: usize,
	/// Those of the group that have such a page, none being yet to be asked.
	events: Vec<SmolStr>,
}

impl EventWalk {
	/// How many events are read at once.
	const AT_ONCE: usize = 10;

	fn cursor(&self) -> PageCursor {
		PageCursor::new(format!(
			"{}.{}.{}",
			self.group,
			self.page,
			self.events.join(",")
		))
	}

	fn parse(cursor: Option<&PageCursor>) -> Result<Self> {
		let Some(cursor) = cursor else {
			return Self {
				group: 1,
				page: 1,
				events: Vec::new(),
			}
			.xok();
		};
		let read = || {
			let mut parts = cursor.as_str().splitn(3, '.');
			let walk = Self {
				group: parts.next()?.parse().ok()?,
				page: parts.next()?.parse().ok()?,
				events: parts
					.next()?
					.split(',')
					.filter(|event| !event.is_empty())
					.map(SmolStr::new)
					.collect(),
			};
			let is_sound =
				walk.events.iter().all(|event| EventPart::is_id(event));
			is_sound.then_some(walk)
		};
		read().ok_or_else(|| {
			bevyhow!("`{}` is no page of Humanitix's", cursor.as_str())
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn walks_from_where_it_was() {
		let id = SmolStr::new("5ac598ccd8fe7c0c0f212e2a");
		for events in [vec![], vec![id.clone()], vec![id.clone(), id]] {
			let walk = EventWalk {
				group: 3,
				page: 2,
				events,
			};
			EventWalk::parse(Some(&walk.cursor()))
				.unwrap()
				.xpect_eq(walk);
		}
		for cursor in ["", "1", "1.1", "1.1.../tags"] {
			EventWalk::parse(Some(&PageCursor::new(cursor))).xpect_err();
		}
	}
}
