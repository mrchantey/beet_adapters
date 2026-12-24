//! [`ServeBusyFeed`], the nights taken here as another place reads them.
use super::busy_ledger::*;
use crate::account::nearest_secrets;
use crate::prelude::*;
use beet::prelude::*;

/// Serves the nights the calendars beneath it hold as a secret `.ics` address,
/// `feeds/<subscriber>/<the secret>.ics`, to one place.
///
/// Two places are kept in step by a feed each, around both of their calendars:
///
/// ```bsx
/// <ServeBusyFeed subscriber="lakeside-lets" secret="LETS_FEED" grace="3h">
/// 	<ServeBusyFeed subscriber="harbour-stays" secret="STAYS_FEED" grace="12h">
/// 		<Route path="lets"><IcsFeed place="lakeside-lets" url="LETS_CALENDAR" zone="Australia/Sydney"/></Route>
/// 		<Route path="stays"><IcsFeed place="harbour-stays" url="STAYS_CALENDAR" zone="Australia/Sydney"/></Route>
/// 	</ServeBusyFeed>
/// </ServeBusyFeed>
/// ```
///
/// - **Every night but the subscriber's own**, whose calendar is the one
///   beneath whose [`IcsFeed::place`], or else product, is its name. A block of
///   ours it exports again is told from a booking of its own by the
///   [`ServedNight`]s kept in the package's tables, which it so needs.
/// - **Whole nights and the word `Busy`**, never a guest. A night is taken by
///   what lasts to the midnight ending its day, so a stay leaves the day it
///   checks out free, and a meeting takes none.
/// - **A calendar that cannot be read is no feed at all**, `503` and never one
///   with its nights free. One read from a feed keeps what it last read.
/// - **The secret is what lets a place in**, there being no other way for it to
///   sign in, so it is 16 letters or more, and the address is the
///   subscriber's alone. A server's log holds the path of each request, this
///   one's among them, so it is no log to share.
///
/// It is for one house: a place that lists two is two names here, each with a
/// feed of its own.
///
/// Two holes remain, in what the places themselves do not say:
///
/// - A booking the subscriber took just before it read our block of the same
///   night looks like that block. The night is taken all the same, and nobody
///   is told of the clash. Should the first booking then be canceled, the
///   others see the night free until `grace` has passed.
/// - A place that adds days to prepare around the nights it imports, and
///   exports them, may have its block grow by a night each round. Let one place
///   alone add them.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = hook_ext::entity_hook(|entity| {
	entity.queue(ServeBusyFeed::land);
}))]
pub struct ServeBusyFeed {
	/// The place that reads it, whose own nights are left out, in letters,
	/// digits, `-` and `_`.
	pub subscriber: SmolStr,
	/// The name of the secret in its path.
	pub secret: SmolStr,
	/// How long the subscriber's own calendar may lag behind what it was
	/// served, ie how often it says it reads one.
	pub grace: Duration,
	/// The calendars served, by name or id, every one beneath it where there
	/// are none. The subscriber's own is read whether or not it is among them.
	#[reflect(default)]
	pub calendars: Vec<SmolStr>,
}

impl ServeBusyFeed {
	/// How far ahead nights are served, as far as places take a booking.
	const DAYS_AHEAD: i64 = 2 * 365;
	/// How many nights are written down at once, as many as every table takes.
	const BATCH: usize = 100;
	/// The shortest secret nobody would guess.
	const SHORTEST: usize = 16;

	/// Mount its route, in place of any it had.
	fn land(mut entity: EntityWorldMut) -> Result {
		let Some(this) = entity.get::<Self>().cloned() else {
			return OK;
		};
		let is_name = |char: char| {
			char.is_ascii_alphanumeric() || matches!(char, '-' | '_')
		};
		if this.subscriber.is_empty() || !this.subscriber.chars().all(is_name) {
			bevybail!(
				"a feed's subscriber is letters, digits, `-` and `_`, and \
				 `{}` is not",
				this.subscriber
			);
		}
		let tag = entity.id();
		entity.world_scope(|world| {
			let before = world
				.query_filtered::<(Entity, &ChildOf), With<BusyFeed>>()
				.iter(world)
				.filter(|(_, child_of)| child_of.parent() == tag)
				.map(|(route, _)| route)
				.collect::<Vec<_>>();
			for route in before {
				world.despawn(route);
			}
			// no verb: a place's alone, and a stranger
			world.spawn((
				ChildOf(tag),
				PathPartial::new(format!("feeds/{}/:file", this.subscriber)),
				BusyFeed::default(),
				RefuseAgents::default(),
			));
		});
		OK
	}

	/// Whether `file` is what this feed is served as.
	async fn is_named(
		&self,
		secret: &StoredSecret,
		file: &str,
	) -> Result<bool> {
		let secret = secret
			.get()
			.await?
			.ok_or_else(|| bevyhow!("{} is empty", secret.describe()))?;
		let secret = secret.expose().trim();
		if secret.len() < Self::SHORTEST {
			bevybail!(
				"the secret `{}` is shorter than {} letters, and is all that \
				 keeps a stranger out",
				self.secret,
				Self::SHORTEST
			);
		}
		file.strip_suffix(".ics")
			.is_some_and(|given| {
				digest_ext::constant_time_eq(
					given.as_bytes(),
					secret.as_bytes(),
				)
			})
			.xok()
	}

	/// The file as it stands now, what it serves written down.
	async fn write(&self, tag: &AsyncEntity) -> Result<IcalComponent> {
		// 1. what every calendar holds
		let now = Timestamp::now();
		let first = Date::from(now).add_days(-1);
		let held = async_ext::try_join_all(
			self.calendars_beneath(tag)
				.await?
				.into_iter()
				.map(|calendar| calendar.held(first)),
		)
		.await?;
		// 2. what of it the subscriber is served, kept before it is told
		let tables = PackageTableStore::resolve(tag).await?;
		let table = tables.table::<ServedNight>();
		let served = BusyLedger::new(table.get_all().await?).serve(
			&self.subscriber,
			self.grace,
			&held,
			first,
			now,
		);
		let removed = served
			.removed
			.iter()
			.map(|row| table.remove_write(row.key(), Precondition::Any).xok());
		let writes = served
			.written
			.iter()
			.map(|row| table.put_write(row.clone(), Precondition::Any))
			.chain(removed)
			.collect::<Result<Vec<_>>>()?;
		// each night stands alone, so a batch refused leaves those before it
		// true, and the file unserved
		for batch in writes.chunks(Self::BATCH) {
			tables.apply(batch.to_vec()).await?;
		}
		// 3. each run of nights one block
		let mut calendar = IcalComponent::calendar();
		let mut blocks = Vec::<(Date, Date)>::new();
		for night in served.nights {
			match blocks.last_mut() {
				Some((_, end)) if *end == night => *end = night.add_days(1),
				_ => blocks.push((night, night.add_days(1))),
			}
		}
		calendar.components = blocks
			.into_iter()
			.map(|(first, end)| self.block(first, end, now))
			.collect();
		calendar.xok()
	}

	/// The nights from `first` to the day `end` is checked out on. Its `UID` is
	/// the same each time it is served, and says nothing.
	fn block(&self, first: Date, end: Date, now: Timestamp) -> IcalComponent {
		let uid = digest_ext::stable_u64(
			format!("{}/{first}/{end}", self.subscriber).as_bytes(),
		);
		let mut block = IcalComponent::new("VEVENT");
		block.push(IcalProperty::new("UID", format!("{uid:016x}@busy")));
		block.push(IcalTime::Utc(now).write("DTSTAMP"));
		block.push(IcalTime::Day(first).write("DTSTART"));
		block.push(IcalTime::Day(end).write("DTEND"));
		block.push(IcalProperty::new("SUMMARY", "Busy"));
		block
	}

	/// The calendars served.
	///
	/// # Errors
	/// Errors where one named is not there, or the subscriber's own is landed
	/// elsewhere, its echoes then being taken for bookings.
	async fn calendars_beneath(
		&self,
		tag: &AsyncEntity,
	) -> Result<Vec<PlaceCalendar>> {
		type Params<'w, 's> = (
			Query<
				'w,
				's,
				(Entity, &'static Calendars, Option<&'static IcsFeed>),
			>,
			Query<'w, 's, &'static ChildOf>,
			AncestorQuery<'w, 's, Entity, With<Router>>,
		);
		// 1. every account's
		let accounts = tag
			.with_state::<Params, _>(|tag, (calendars, parents, routers)| {
				let router = routers.get(tag).ok();
				calendars
					.iter()
					.filter_map(|(entity, calendars, feed)| {
						let is_under = |root: Entity| {
							entity == root
								|| parents
									.iter_ancestors(entity)
									.any(|above| above == root)
						};
						let place = match feed {
							Some(feed) => feed.place.clone(),
							None => calendars.product().into(),
						};
						match is_under(tag) {
							true => Some((place, calendars.clone(), true)),
							false => router
								.is_some_and(is_under)
								.then(|| (place, calendars.clone(), false)),
						}
					})
					.collect::<Vec<_>>()
			})
			.await?;
		let is_own = |place: &SmolStr| *place == self.subscriber;
		if accounts
			.iter()
			.any(|(place, _, is_in)| is_own(place) && !is_in)
			&& !accounts
				.iter()
				.any(|(place, _, is_in)| is_own(place) && *is_in)
		{
			bevybail!(
				"the calendar of `{}` is not beneath the feed served to it, \
				 which could not tell its bookings from what it was served: \
				 put the feed around both",
				self.subscriber
			);
		}
		// 2. each calendar of them
		let accounts = accounts.into_iter().filter(|(.., is_in)| *is_in).map(
			|(place, calendars, _)| async move {
				calendars
					.list()
					.await?
					.into_iter()
					.map(|calendar| PlaceCalendar {
						place: place.clone(),
						calendars: calendars.clone(),
						calendar,
					})
					.collect::<Vec<_>>()
					.xok::<BevyError>()
			},
		);
		let calendars = async_ext::try_join_all(accounts)
			.await?
			.into_iter()
			.flatten()
			.collect::<Vec<_>>();
		// 3. those asked for
		if let Some(missing) = self
			.calendars
			.iter()
			.find(|name| !calendars.iter().any(|held| held.is_named(name)))
		{
			bevybail!("there is no calendar `{missing}` beneath it");
		}
		calendars
			.into_iter()
			.filter(|held| {
				self.calendars.is_empty()
					// what comes back in it is known for an echo
					|| is_own(&held.place)
					|| self.calendars.iter().any(|name| held.is_named(name))
			})
			.collect::<Vec<_>>()
			.xok()
	}
}

/// One calendar of a place.
struct PlaceCalendar {
	place: SmolStr,
	calendars: Calendars,
	calendar: Calendar,
}

impl PlaceCalendar {
	fn is_named(&self, name: &str) -> bool {
		self.calendar.name == name || self.calendar.id.as_str() == name
	}

	/// The nights it holds from `first`.
	async fn held(self, first: Date) -> Result<HeldNights> {
		let last = first.add_days(ServeBusyFeed::DAYS_AHEAD);
		let days = EventSpan::Days(DateRange::days(first, last)?);
		let during = days.range_in(&self.calendar.zone)?;
		let busy = self
			.calendars
			.busy(self.calendar.id.clone(), during)
			.await?;
		HeldNights {
			nights: HeldNights::nights(
				&busy,
				&self.calendar.zone,
				first,
				last,
			)?,
			place: self.place,
			calendar: self.calendar.id,
			as_of: busy.as_of,
		}
		.xok()
	}
}

/// Answer the nights taken to the one place that knows this address, writing
/// down which it was served.
///
/// Mounted by [`ServeBusyFeed`]. Anybody else is answered `404`, and a `HEAD`
/// is answered and nothing written down.
#[action(route)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn BusyFeed(
	/// The secret, and `.ics`.
	#[param]
	file: SmolStr,
	cx: ActionContext<Request>,
) -> Result<Response> {
	let (tag, feed, secret) = cx
		.caller
		.with_world(|world, entity| {
			let (tag, feed) = world
				.with_state::<AncestorQuery<(Entity, &ServeBusyFeed)>, _>(
					|feeds| {
						feeds.get(entity).map(|(tag, feed)| (tag, feed.clone()))
					},
				)
				.map_err(|_| {
					bevyhow!("this route is beneath no `<ServeBusyFeed/>`")
				})?;
			let store = nearest_secrets(world, tag);
			let secret = SecretRef::new(feed.secret.clone());
			(tag, feed, StoredSecret::new(store, secret)).xok::<BevyError>()
		})
		.await??;
	let tag = cx.caller.world().entity(tag);
	let answer = async {
		if !feed.is_named(&secret, &file).await? {
			return Response::from_status(StatusCode::NOT_FOUND).xok();
		}
		match cx.input.method() {
			HttpMethod::Head => Response::ok().xok(),
			HttpMethod::Get => Response::ok_body(
				feed.write(&tag).await?.write(),
				MediaType::Other("text/calendar".into()),
			)
			// one kept on the way would be read by nobody we know of
			.with_header("cache-control", "private, no-store")
			.xok(),
			_ => Response::from_status(StatusCode::METHOD_NOT_ALLOWED).xok(),
		}
	};
	match answer.await {
		Ok(response) => response,
		Err(err) => {
			// told no more than to ask again
			let err: BevyError = err;
			error!("the feed of `{}` was not served: {err}", feed.subscriber);
			Response::from_status(StatusCode::SERVICE_UNAVAILABLE)
		}
	}
	.xok()
}

#[cfg(test)]
mod test {
	use super::super::feed_mock::*;
	use super::*;
	use crate::testing::*;

	const LETS: &str = "mock-credential-lets-reads-this";
	const STAYS: &str = "mock-credential-stays-reads-this";

	/// Two places, each served what the other holds.
	const SCENE: &str = r#"
		<Router>
			<ServeBusyFeed subscriber="lets" secret="LETS_FEED" grace="0s">
				<ServeBusyFeed subscriber="stays" secret="STAYS_FEED" grace="0s" calendars=["lets"]>
					<Route path="lets"><IcsFeed place="lets" url="LETS_CALENDAR" zone="Australia/Sydney" refresh="0s"/></Route>
					<Route path="stays"><IcsFeed place="stays" url="STAYS_CALENDAR" zone="Australia/Sydney" refresh="0s"/></Route>
				</ServeBusyFeed>
			</ServeBusyFeed>
		</Router>
	"#;

	/// A day so many from today.
	fn day(ahead: i64) -> Date { Date::today().add_days(ahead) }

	/// What a place writes of a stay from one day to another.
	fn stay(uid: &str, from: i64, to: i64) -> String {
		let write = |name, ahead| IcalTime::Day(day(ahead)).write(name).value;
		format!(
			"UID:{uid}\nSUMMARY:Reserved for Mira\nDTSTART;VALUE=DATE:{}\n\
			 DTEND;VALUE=DATE:{}",
			write("DTSTART", from),
			write("DTEND", to)
		)
	}

	async fn run<Fut>(
		mock: &FeedMock,
		scene: &str,
		test: impl 'static + FnOnce(MockScene) -> Fut,
	) where
		Fut: 'static + Future<Output = Result>,
	{
		mock.transport(&["lets", "stays"])
			.with_secret("LETS_FEED", LETS)
			.with_secret("STAYS_FEED", STAYS)
			.with_secret("SHORT", "guess")
			.run(scene, test)
			.await
			.unwrap();
	}

	/// What the router answers a stranger.
	async fn ask(scene: &MockScene, request: Request) -> Response {
		scene
			.world()
			.with(|world: &mut World| {
				let mut routers =
					world.query_filtered::<Entity, With<Router>>();
				routers.single(world)
			})
			.await
			.unwrap()
			.xmap(|router| scene.world().entity(router))
			.exchange(Arrival::now().stamp(request))
			.await
	}

	/// The blocks `subscriber` is served, as days from today.
	async fn fetch(
		scene: &MockScene,
		subscriber: &str,
		secret: &str,
	) -> Vec<(i64, i64)> {
		let path = format!("/feeds/{subscriber}/{secret}.ics");
		let response = ask(scene, Request::get(path)).await;
		response.status().xpect_eq(StatusCode::OK);
		response
			.headers()
			.first_raw("content-type")
			.unwrap()
			.xpect_contains("text/calendar");
		let file = response.text().await.unwrap();
		file.as_str().xnot().xpect_contains("Mira");
		let file = IcalComponent::parse(&file).unwrap();
		file.children("VEVENT")
			.map(|block| {
				block.text("SUMMARY").xpect_eq("Busy");
				let ahead =
					|name| match IcalTime::read(block.get(name).unwrap())
						.unwrap()
					{
						IcalTime::Day(date) => day(0).days_until(date),
						_ => panic!("a night is a day"),
					};
				(ahead("DTSTART"), ahead("DTEND"))
			})
			.collect()
	}

	/// Both places export what they import, as their own.
	#[beet::test]
	async fn keeps_two_places_in_step() {
		let mock = FeedMock::default();
		mock.export("lets", &[&stay("a", 10, 12), &stay("b", 12, 13)]);
		mock.export("stays", &[]);
		run(&mock.clone(), SCENE, async move |scene| {
			let lets = async || fetch(&scene, "lets", LETS).await;
			let stays = async || fetch(&scene, "stays", STAYS).await;
			lets().await.xpect_empty();
			stays().await.xpect_eq(vec![(10, 13)]);
			// its block comes back, and is known for one
			mock.export("stays", &[&stay("new", 10, 13), &stay("c", 20, 22)]);
			lets().await.xpect_eq(vec![(20, 22)]);
			// a guest cancels, and nobody holds the night for anybody else
			mock.export("lets", &[&stay("b", 12, 13), &stay("d", 20, 22)]);
			lets().await.xpect_eq(vec![(20, 22)]);
			stays().await.xpect_eq(vec![(12, 13)]);
			// one sold there meanwhile is its own, once it had time to catch up
			time_ext::sleep_millis(5).await;
			lets().await.xpect_eq(vec![(10, 12), (20, 22)]);
			OK
		})
		.await;
	}

	#[beet::test]
	async fn lets_in_its_subscriber_alone() {
		let mock = FeedMock::default();
		// more nights than one batch of rows holds
		mock.export("lets", &[&stay("a", 10, 130)]);
		mock.export("stays", &[]);
		run(&mock, SCENE, async move |scene| {
			let status = async |request| ask(&scene, request).await.status();
			for path in [
				"/feeds/stays/guess.ics".to_string(),
				format!("/feeds/stays/{STAYS}"),
				// another's
				format!("/feeds/stays/{LETS}.ics"),
				"/feeds/stays/.ics".into(),
			] {
				status(Request::get(path))
					.await
					.xpect_eq(StatusCode::NOT_FOUND);
			}
			let path = format!("/feeds/stays/{STAYS}.ics");
			// looking is not reading
			status(Request::head(&path)).await.xpect_eq(StatusCode::OK);
			let rows = async || {
				scene.tables().await?.table::<ServedNight>().get_all().await
			};
			rows().await?.xpect_empty();
			status(Request::get(&path)).await.xpect_eq(StatusCode::OK);
			let nights = rows()
				.await?
				.into_iter()
				.map(|row| {
					row.origin.as_str().xpect_eq("lets");
					day(0).days_until(row.night)
				})
				.collect::<std::collections::BTreeSet<_>>();
			nights.xpect_eq((10..130).collect());
			OK
		})
		.await;
	}

	/// Served whole or not at all, saying nothing of why.
	#[beet::test(timeout_ms = 60_000)]
	async fn is_never_read_as_free() {
		let feed = |attributes: &str, beneath: &str, beside: &str| {
			format!(
				"<Router><ServeBusyFeed subscriber=\"stays\" grace=\"0s\" \
				 {attributes}>{beneath}</ServeBusyFeed>{beside}</Router>"
			)
		};
		let calendar = |place: &str| {
			format!(
				"<Route path=\"{place}\"><IcsFeed place=\"{place}\" \
				 url=\"{}_CALENDAR\" zone=\"Australia/Sydney\"/></Route>",
				place.to_uppercase()
			)
		};
		let (lets, stays) = (calendar("lets"), calendar("stays"));
		let secret = r#"secret="STAYS_FEED""#;
		for (scene, lets_reads, given) in [
			// a calendar nobody has read yet
			(feed(secret, &lets, ""), false, STAYS),
			// its own where its echoes would be taken for bookings
			(feed(secret, &lets, &stays), true, STAYS),
			(
				feed(r#"secret="STAYS_FEED" calendars=["shed"]"#, &lets, ""),
				true,
				STAYS,
			),
			// a secret anybody might guess
			(feed(r#"secret="SHORT""#, &lets, ""), true, "guess"),
		] {
			let mock = FeedMock::default();
			mock.export("stays", &[]);
			if lets_reads {
				mock.export("lets", &[&stay("a", 10, 12)]);
			}
			run(&mock, &scene, async move |scene| {
				let path = format!("/feeds/stays/{given}.ics");
				let response = ask(&scene, Request::get(path)).await;
				response.status().xpect_eq(StatusCode::SERVICE_UNAVAILABLE);
				response.text().await?.xpect_eq("");
				OK
			})
			.await;
		}
	}
}
