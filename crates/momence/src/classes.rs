//! The classes and events of a studio, who is let into them, and the passes
//! that would.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Number;
use serde_json::json;

/// The classes and events on some days, one canceled too.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MomenceClasses(
	/// The first and last day, ie `2026-12-24/2026-12-31`.
	#[param]
	days: SmolStr,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let classes = ProductMount::own_of::<MomenceClient>(&cx.caller)
		.await?
		.classes(DateRange::parse(&days)?, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &classes)
}

/// One class, how many wait for it too, `null` where there is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MomenceGetClass(
	/// Its `id`, as `momence/classes` has it.
	#[param]
	class: i64,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let class = ProductMount::own_of::<MomenceClient>(&cx.caller)
		.await?
		.class(class)
		.await?;
	MediaBytes::serialize(MediaType::Json, &class)
}

/// The memberships and packs a member may book with now, and what is left of
/// each.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MomencePasses(
	/// Their id, as `contacts/find` has it.
	#[param]
	member: i64,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let passes = ProductMount::own_of::<MomenceClient>(&cx.caller)
		.await?
		.passes(member)
		.await?;
	MediaBytes::serialize(MediaType::Json, &passes)
}

/// Give a member a place at a class for free, no page saying that a full one is
/// refused.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MomenceAdd(
	/// Its `id`, as `momence/classes` has it.
	#[param]
	class: i64,
	/// Their id, as `contacts/find` has it.
	#[param]
	member: i64,
	/// Names this act, so asking again adds them once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<MomenceClient>(&cx.caller).await?;
	let place = client
		.add(
			&client.receipts(&cx.caller),
			class,
			member,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &place)
}

/// Have a member wait for a class, a pass of theirs being used should a place
/// come free.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MomenceWait(
	/// Its `id`, as `momence/classes` has it.
	#[param]
	class: i64,
	/// Their id, as `contacts/find` has it.
	#[param]
	member: i64,
	/// Names this act, so asking again adds them once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<MomenceClient>(&cx.caller).await?;
	let waiting = client
		.wait_for(
			&client.receipts(&cx.caller),
			class,
			member,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &waiting)
}

/// Say that whoever has a place at a class has come.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MomenceCheckIn(
	/// Its id, as `bookings/list` has it.
	#[param]
	booking: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let booking = BookingId::parse(&booking)?;
	ProductMount::own_of::<MomenceClient>(&cx.caller)
		.await?
		.check_in(&booking, true)
		.await?;
	MediaBytes::serialize(MediaType::Json, &booking)
}

/// Say that whoever has a place at a class has not come after all.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MomenceUndoCheckIn(
	/// Its id, as `bookings/list` has it.
	#[param]
	booking: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let booking = BookingId::parse(&booking)?;
	ProductMount::own_of::<MomenceClient>(&cx.caller)
		.await?
		.check_in(&booking, false)
		.await?;
	MediaBytes::serialize(MediaType::Json, &booking)
}

/// One time a class or an event is held.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MomenceClass {
	pub id: i64,
	pub name: SmolStr,
	/// Momence's own word, ie `fitness`, told by a list alone. A `course` or a
	/// `semester` is the whole of one, each of its classes being listed too.
	pub kind: Option<SmolStr>,
	pub span: TimeSpan,
	pub teacher: Option<SmolStr>,
	/// The name of where it is, `None` for one online.
	pub place: Option<SmolStr>,
	/// `None` where Momence gives none.
	pub capacity: Option<u32>,
	pub booked: Option<u32>,
	/// How many wait for a place, told of one class alone.
	pub waiting: Option<u32>,
	/// How many may.
	pub waiting_capacity: Option<u32>,
	pub canceled: bool,
	/// Not yet shown to anybody.
	pub draft: bool,
}

/// A place at a class.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MomencePlace {
	/// What `bookings/cancel` takes.
	pub booking: BookingId,
}

/// A place on a class's waitlist, which no call takes away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MomenceWaiting {
	pub id: SmolStr,
}

/// A membership or a pack that a member has bought and may use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MomencePass {
	pub id: i64,
	/// `None` for one with no membership behind it.
	pub name: Option<SmolStr>,
	/// Momence's own word, ie `subscription` or `package-events`.
	pub kind: SmolStr,
	#[serde(
		default,
		skip_serializing_if = "Option::is_none",
		with = "timestamp_iso8601::option"
	)]
	pub start: Option<Timestamp>,
	/// When it renews or ends.
	#[serde(
		default,
		skip_serializing_if = "Option::is_none",
		with = "timestamp_iso8601::option"
	)]
	pub end: Option<Timestamp>,
	/// On hold, so of no use until it is not.
	pub frozen: bool,
	/// How many event credits a pack has left.
	pub credits_left: Option<Number>,
	/// How much a pack of money still holds, no page saying in what unit or
	/// currency.
	pub money_left: Option<Number>,
	/// How many classes it has paid for in this period, or classes and
	/// appointments together where one limit is on both.
	pub used: Option<Number>,
	/// That limit, `None` where there is none.
	pub limit: Option<Number>,
	/// How many appointments it has paid for in this period, where they have a
	/// limit of their own.
	pub appointments_used: Option<Number>,
	/// That limit.
	pub appointments_limit: Option<Number>,
}

/// By [its page](https://api.docs.momence.com/reference/apiv2hostmembersboughtmembershipscontroller_list).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePass {
	id: i64,
	#[serde(rename = "type")]
	kind: SmolStr,
	#[serde(default)]
	start_date: Option<SmolStr>,
	#[serde(default)]
	end_date: Option<SmolStr>,
	#[serde(default)]
	is_frozen: bool,
	#[serde(default)]
	event_credits_left: Option<Number>,
	#[serde(default)]
	money_credits_left: Option<Number>,
	#[serde(default)]
	usage_limit_for_sessions: Option<Number>,
	#[serde(default)]
	used_sessions: Option<Number>,
	#[serde(default)]
	usage_limit_for_appointments: Option<Number>,
	#[serde(default)]
	used_appointments: Option<Number>,
	#[serde(default)]
	combined_usage_limit: Option<Number>,
	#[serde(default)]
	combined_usage: Option<Number>,
	#[serde(default)]
	membership: Option<WireNamed>,
}

impl MomencePass {
	fn read(pass: WirePass) -> Result<Self> {
		let time = |text: Option<SmolStr>| {
			said(text)
				.map(|text| {
					Timestamp::parse_rfc3339(&text)
						.ok_or_else(|| bevyhow!("`{text}` is no time"))
				})
				.transpose()
		};
		// a limit is on both together, or on each by itself
		let ((used, limit), (appointments_used, appointments_limit)) =
			match pass.combined_usage_limit {
				Some(limit) => {
					((pass.combined_usage, Some(limit)), (None, None))
				}
				None => (
					(pass.used_sessions, pass.usage_limit_for_sessions),
					(pass.used_appointments, pass.usage_limit_for_appointments),
				),
			};
		Self {
			id: pass.id,
			name: said(pass.membership.map(|membership| membership.name)),
			kind: pass.kind,
			start: time(pass.start_date)?,
			end: time(pass.end_date)?,
			frozen: pass.is_frozen,
			credits_left: pass.event_credits_left,
			money_left: pass.money_credits_left,
			used,
			limit,
			appointments_used,
			appointments_limit,
		}
		.xok()
	}
}

impl MomenceClass {
	fn read(class: WireSession, client: &MomenceClient) -> Result<Self> {
		Self {
			id: class.id,
			name: class.name,
			kind: class.kind,
			span: client.span(class.starts_at, class.ends_at)?,
			teacher: class.teacher.and_then(|teacher| teacher.name()),
			place: said(class.in_person_location.map(|place| place.name)),
			capacity: class.capacity,
			booked: class.booking_count,
			waiting: class.waitlist_booking_count,
			waiting_capacity: class.waitlist_capacity,
			canceled: class.is_cancelled,
			draft: class.is_draft,
		}
		.xok()
	}

	/// What it is, when, and how full, for whoever is asked to consent.
	fn line(&self) -> Result<String> {
		let taken = match (self.booked, self.capacity) {
			(Some(booked), Some(capacity)) => {
				format!(", {booked} of its {capacity} places taken")
			}
			_ => default(),
		};
		format!(
			"`{}`, {} to {}{taken}",
			self.name,
			self.span.start.format_rfc3339()?,
			self.span.end.format_rfc3339()?,
		)
		.xok()
	}
}

/// The lines shown to whoever is asked to consent.
impl MomenceClient {
	pub(crate) async fn describe_add(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let (member, class) = Self::describe_joining(&cx).await?;
		format!("a free place for {member} at {class}").xok()
	}

	pub(crate) async fn describe_wait(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let (member, class) = Self::describe_joining(&cx).await?;
		format!(
			"{member} waiting for {class}. Should a place come free, a pass \
			 of theirs pays for it"
		)
		.xok()
	}

	/// The member and the class a call names, in words.
	async fn describe_joining(
		cx: &ActionContext<Request>,
	) -> Result<(String, String)> {
		let client = ProductMount::own_of::<Self>(&cx.caller).await?;
		let id = |name: &str| {
			Verb::argument(&cx.input, name)?
				.parse::<i64>()?
				.xok::<BevyError>()
		};
		let class = client.need_class(id("class")?).await?;
		let member = client.need_member(id("member")?).await?;
		(member, class.line()?).xok()
	}

	pub(crate) async fn describe_place(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let client = ProductMount::own_of::<Self>(&cx.caller).await?;
		let booking = BookingId::parse(&Verb::argument(&cx.input, "booking")?)?;
		let (class, place) = client.need_place("get booking", &booking).await?;
		format!(
			"{} at {}",
			place.member.name().unwrap_or_else(|| format!(
				"member {}",
				place.member.id
			)
			.into()),
			MomenceClass::read(class, &client)?.line()?
		)
		.xok()
	}
}

impl MomenceClient {
	/// A page of the classes and events starting within `days`.
	pub async fn classes(
		&self,
		days: DateRange,
		page: Option<PageCursor>,
	) -> Result<Paged<MomenceClass>> {
		let (first, last) = days.to_days()?;
		let page = match &page {
			Some(page) => page.as_str().parse()?,
			None => 0,
		};
		let (found, next) = self
			.page::<WireSession>(
				"list classes",
				self.sessions(first, last)?,
				page,
				Self::MOST,
			)
			.await?;
		let mut items = Vec::new();
		for class in found {
			if (first..=last).contains(&self.day(class.starts_at)?) {
				items.push(MomenceClass::read(class, self)?);
			}
		}
		Paged {
			items,
			next: next.map(|page| PageCursor::new(page.to_string())),
		}
		.xok()
	}

	/// `None` where there is none.
	pub async fn class(&self, id: i64) -> Result<Option<MomenceClass>> {
		self.session(id)
			.await?
			.map(|class| MomenceClass::read(class, self))
			.transpose()
	}

	async fn need_class(&self, id: i64) -> Result<MomenceClass> {
		self.class(id).await?.ok_or_else(|| {
			Self::failure(
				"get class",
				ApiFailureKind::NotFound,
				format!("there is no class `{id}`"),
			)
		})
	}

	/// The name of the member `id`, or their id where they have none.
	async fn need_member(&self, id: i64) -> Result<String> {
		let member = self.find_member(id).await?.ok_or_else(|| {
			Self::failure(
				"get member",
				ApiFailureKind::NotFound,
				format!("there is no member `{id}`"),
			)
		})?;
		member
			.name()
			.map_or_else(|| format!("member {id}"), String::from)
			.xok()
	}

	/// What `member` has bought and may use, one on hold too.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where there is no such member.
	pub async fn passes(&self, member: i64) -> Result<Vec<MomencePass>> {
		let request = Request::get(format!(
			"host/members/{member}/bought-memberships/active"
		))
		.with_param("includeFrozen", "true");
		self.all::<WirePass>("list passes", request)
			.await?
			.into_iter()
			.map(MomencePass::read)
			.collect()
	}

	/// Give `member` a place at `class` for free
	/// ([Add a member to a session for free](https://api.docs.momence.com/reference/apiv2hostsessionscontroller_addtosessionforfree)),
	/// at that one alone where it recurs.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Conflict`] where they have one, or the
	/// class is canceled or over.
	pub fn add(
		&self,
		receipts: &CallReceipts,
		class: i64,
		member: i64,
		token: CallToken,
	) -> Reply<MomencePlace> {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct Added {
			session_booking_id: i64,
		}
		const ACTION: &str = "add to class";
		let client = self.clone();
		CallReceipts::once(
			Some(receipts),
			"momence/add",
			token,
			(class, member),
			move |_| {
				Box::pin(async move {
					client.check_open(ACTION, class, member).await?;
					let path = format!("host/sessions/{class}/bookings/free");
					let request =
						Request::post(path).with_json_body(&json!({
							"memberId": member,
							"createRecurringBooking": false,
						}))?;
					let added = client
						.api
						.send(ACTION, request, Resend::Once {
							look: "look for them in `bookings/list` of that day",
						})
						.await?
						.json::<Added>()?;
					MomencePlace {
						booking: BookingRef::Place {
							class,
							booking: added.session_booking_id,
						}
						.id()?,
					}
					.xok()
				})
			},
			|place| vec![place.booking.as_str().into()],
			|made| {
				Box::pin(async move {
					let [booking] = made.as_slice() else {
						bevybail!("its receipt names no place");
					};
					MomencePlace {
						booking: BookingId::parse(booking)?,
					}
					.xok()
				})
			},
		)
	}

	/// Have `member` wait for `class`
	/// ([Add a member to a session waitlist](https://api.docs.momence.com/reference/apiv2hostsessionscontroller_addtowaitlist)),
	/// "the best matching membership" of theirs paying should a place come free.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Conflict`] where they have a place, wait
	/// already, or as many wait as may.
	pub fn wait_for(
		&self,
		receipts: &CallReceipts,
		class: i64,
		member: i64,
		token: CallToken,
	) -> Reply<MomenceWaiting> {
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct Added {
			waitlist_booking_id: i64,
		}
		const ACTION: &str = "add to waitlist";
		let client = self.clone();
		CallReceipts::once(
			Some(receipts),
			"momence/wait",
			token,
			(class, member),
			move |_| {
				Box::pin(async move {
					client.check_open(ACTION, class, member).await?;
					let path =
						format!("host/sessions/{class}/waitlist/bookings");
					let request = Request::post(path)
						.with_json_body(&json!({ "memberId": member }))?;
					let added = client
						.api
						.send(ACTION, request, Resend::Once {
							look: "ask again, which is refused where they wait \
							       already",
						})
						.await?
						.json::<Added>()?;
					MomenceWaiting {
						id: added.waitlist_booking_id.to_string().into(),
					}
					.xok()
				})
			},
			|waiting| vec![waiting.id.clone()],
			|made| {
				Box::pin(async move {
					let [id] = made.as_slice() else {
						bevybail!("its receipt names no place in a waitlist");
					};
					MomenceWaiting { id: id.clone() }.xok()
				})
			},
		)
	}

	/// Error where `class` takes nobody more, or has `member` already, neither
	/// of which a page says Momence refuses.
	async fn check_open(
		&self,
		action: &'static str,
		class: i64,
		member: i64,
	) -> Result {
		let held = self.session(class).await?.ok_or_else(|| {
			Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("there is no class `{class}`"),
			)
		})?;
		let refuse = |why: &str| {
			Err(Self::failure(action, ApiFailureKind::Conflict, why))
		};
		if held.is_cancelled {
			return refuse("the class is canceled");
		}
		if held.is_over() {
			return refuse("the class is over");
		}
		let is_there = self.places(class).await?.iter().any(|place| {
			place.member.id == member && place.cancelled_at.is_none()
		});
		match is_there {
			true => refuse("they have a place there already"),
			false => OK,
		}
	}

	/// Say whether whoever `booking` is for has come
	/// ([check in](https://api.docs.momence.com/reference/apiv2hostsessionbookingcheckincontroller_addsessionbookingcheckin),
	/// [undo it](https://api.docs.momence.com/reference/apiv2hostsessionbookingcheckincontroller_removesessionbookingcheckin)).
	pub async fn check_in(
		&self,
		booking: &BookingId,
		has_come: bool,
	) -> Result {
		const ACTION: &str = "check in";
		let path =
			Self::place_path(ACTION, booking, "/check-in", "checked in")?;
		let request = match has_come {
			true => Request::post(path),
			false => Request::delete(path),
		};
		self.settle(ACTION, booking, request, |_, place| {
			(place.checked_in == has_come).xok()
		})
		.await
	}
}
