//! [`MatrixPosts`], what is said, asked for as it is.
use crate::link::*;
use crate::prelude::*;
use crate::types::*;
use beet::exports::futures_lite::future;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What [`sync`](https://spec.matrix.org/latest/client-server-api/#syncing)
/// tells of every room the account is in.
#[derive(Clone)]
pub(crate) struct MatrixPosts(pub MatrixLink);

impl MatrixPosts {
	/// The word `watch` names it by.
	pub const RESOURCE: &'static str = "posts";
	/// How long a server holds a request with nothing to answer, and how long
	/// until the connection is given up on.
	const HELD: Duration = Duration::from_secs(50);
	const LONGEST: Duration = Duration::from_secs(58);
	/// The kinds of event it reads.
	const KINDS: [&'static str; 4] = [
		MatrixEvent::MESSAGE,
		MatrixEvent::ENCRYPTED,
		MatrixEvent::REDACTION,
		MatrixEvent::MEMBER,
	];

	/// The filter every request but the first goes by.
	fn filter() -> Json {
		let kinds = Self::KINDS
			.into_iter()
			.chain(MatrixRoomState::KINDS)
			.collect::<Vec<_>>();
		MatrixLink::filter(json!({
			"state": { "types": kinds, "lazy_load_members": true },
			"timeline": { "types": kinds, "limit": 100 },
		}))
	}

	/// What was told between two places, the oldest first, where a sync left
	/// some out, by
	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3roomsroomidmessages>.
	async fn left_out(
		&self,
		room: &str,
		since: &str,
		until: &str,
	) -> Result<Vec<Json>> {
		let filter = json!({
			"types": Self::KINDS, "lazy_load_members": true,
		});
		let mut events = Vec::new();
		let mut from = SmolStr::new(since);
		loop {
			let url = self
				.0
				.client()
				.client_url("v3", &["rooms", room, "messages"]);
			let request = Request::get(url)
				.with_param("dir", "f")
				.with_param("from", &from)
				.with_param("to", until)
				.with_param("limit", "100")
				.with_param("filter", &filter.to_string());
			let page = self.0.read::<MatrixPage>("messages", request).await?;
			for member in MatrixEvent::all(&page.state) {
				self.0.learn_name(room, &member);
			}
			events.extend(page.chunk);
			match page.end {
				Some(end) if end != from && end != until => from = end,
				_ => return events.xok(),
			}
		}
	}

	/// What `joined` tells of `room`, each beside what would not read.
	async fn changes_of(
		&self,
		room: &str,
		joined: MatrixJoined,
		since: &str,
	) -> Result<Vec<Change>> {
		let mut changes = Vec::new();
		// 1. what the room is now
		for event in MatrixEvent::all(&joined.state.events) {
			self.0.learn(room, &event);
		}
		// 2. all that was told of it, once each
		let MatrixTimeline {
			events,
			limited,
			prev_batch,
		} = joined.timeline;
		let mut told = Vec::new();
		if limited && let Some(until) = prev_batch {
			match self.left_out(room, since, &until).await {
				Ok(events) => told = events,
				// one room that will not say holds up no other
				Err(err) if MatrixClient::is_absent(&err) => {
					changes.push(Change::unread(
						Self::RESOURCE,
						format!("{}:{until}", MatrixIds::thread(room, None)?),
						err.to_string(),
					));
				}
				Err(err) => return Err(err),
			}
		}
		let mut seen = HashSet::new();
		told.extend(events);
		told.retain(|event| match event["event_id"].as_str() {
			Some(id) => seen.insert(SmolStr::new(id)),
			None => true,
		});
		// 3. from when the account came to be in it
		let me = self.0.me().await?;
		let came = told.iter().rposition(|event| {
			event["type"] == MatrixEvent::MEMBER
				&& event["state_key"] == me.as_str()
				&& event["content"]["membership"] == "join"
				&& event["unsigned"]["prev_content"]["membership"] != "join"
		});
		// who came and went before that is not told of
		if came.is_some() {
			self.0.forget_members(room);
		}
		for event in told.drain(came.unwrap_or_default()..) {
			let id = event["event_id"].as_str().map(MatrixIds::post);
			let heard = match MatrixEvent::deserialize(event) {
				Ok(event) => self.hear(room, event).await,
				Err(err) => Err(err.into()),
			};
			match (heard, id) {
				(Ok(change), _) => changes.extend(change),
				// the server's own trouble passes, and is asked of again
				(Err(err), _)
					if err
						.downcast_ref::<ApiError>()
						.is_some_and(|err| !Self::is_final(err)) =>
				{
					return Err(err);
				}
				(Err(err), Some(Ok(id))) => changes.push(Change::unread(
					Self::RESOURCE,
					SmolStr::from(id),
					err.to_string(),
				)),
				(Err(err), _) => return Err(err),
			}
		}
		changes.xok()
	}

	/// Whether asking again gets no other answer.
	fn is_final(err: &ApiError) -> bool {
		matches!(
			err.failure.kind,
			ApiFailureKind::NotFound | ApiFailureKind::Forbidden
		)
	}

	/// What `event` tells of `room`, `None` where nobody else said anything.
	async fn hear(
		&self,
		room: &str,
		event: MatrixEvent,
	) -> Result<Option<Change>> {
		let me = self.0.me().await?;
		if event.state_key.is_some() {
			self.0.learn(room, &event);
			return None.xok();
		}
		if event.sender == me {
			return None.xok();
		}
		match event.kind.as_str() {
			MatrixEvent::REDACTION => self.hear_deletion(room, &event).await,
			// told of once a room, so one is not silent and fills no list
			MatrixEvent::ENCRYPTED => {
				let thread = MatrixIds::thread(room, None)?;
				Change::unread(
					Self::RESOURCE,
					format!("encrypted:{thread}"),
					"this room is encrypted, so nothing said in it is told of",
				)
				.xsome()
				.xok()
			}
			_ => self.hear_message(room, &event).await,
		}
	}

	async fn hear_message(
		&self,
		room: &str,
		event: &MatrixEvent,
	) -> Result<Option<Change>> {
		let me = self.0.me().await?;
		// 1. new words are the event's they are for, where they may replace
		//    it, by
		//    https://spec.matrix.org/latest/client-server-api/#validity-of-replacement-events
		let original = match event.replaces() {
			None => None,
			Some(original) => {
				let original = self.0.event(room, original).await;
				match original {
					Ok(original)
						if original.sender == event.sender
							&& original.kind == event.kind
							&& original.state_key.is_none()
							&& original.replaces().is_none() =>
					{
						Some(original)
					}
					Ok(_) => return None.xok(),
					Err(err) if MatrixClient::is_absent(&err) => {
						return None.xok();
					}
					Err(err) => return Err(err),
				}
			}
		};
		let words = match &original {
			Some(_) => &event.content["m.new_content"],
			None => &event.content,
		};
		let subject = original.as_ref().unwrap_or(event);
		// 2. "must never be automatically responded to", from
		//    https://spec.matrix.org/latest/client-server-api/#mnotice
		let Some(said) = MatrixSaid::read(words, &me) else {
			return None.xok();
		};
		if said.is_notice {
			return None.xok();
		}
		let Some(post) = self.0.post_of(room, subject, words).await? else {
			return None.xok();
		};
		// 3. where it was said, and whether that is to the account
		let held = self.0.room(room).await?.thread;
		let addressed =
			held.kind == VendorThreadKind::Direct || said.mentions_me;
		let thread = match subject.root() {
			None => held,
			Some(root) => VendorThread {
				id: MatrixIds::thread(room, Some(root))?,
				name: held.name,
				kind: VendorThreadKind::Subthread {
					parent: held.id,
					beneath: Some(MatrixIds::post(root)?),
				},
			},
		};
		self.arrival(
			&event.event_id,
			thread,
			addressed,
			match original.is_some() {
				true => PostEvent::Edited(post),
				false => PostEvent::Posted(post),
			},
		)
		.xmap(|change| change.map(Some))
	}

	/// What was taken back, told of its room: the event is emptied of which
	/// thread it was in.
	async fn hear_deletion(
		&self,
		room: &str,
		event: &MatrixEvent,
	) -> Result<Option<Change>> {
		let Some(redacted) = event.redacts() else {
			return None.xok();
		};
		let gone = match self.0.event(room, redacted).await {
			Ok(gone) => gone,
			Err(err) if MatrixClient::is_absent(&err) => return None.xok(),
			Err(err) => return Err(err),
		};
		// a reaction is taken back so too, and nobody is told what the account
		// itself said
		let is_said = matches!(
			gone.kind.as_str(),
			MatrixEvent::MESSAGE | MatrixEvent::ENCRYPTED
		);
		if !is_said || gone.sender == self.0.me().await? {
			return None.xok();
		}
		let thread = self.0.room(room).await?.thread;
		let addressed = thread.kind == VendorThreadKind::Direct;
		self.arrival(&event.event_id, thread, addressed, PostEvent::Deleted {
			author: Some(MatrixIds::actor(&gone.sender)?),
			post: MatrixIds::post(redacted)?,
		})
		.xmap(|change| change.map(Some))
	}

	fn arrival(
		&self,
		id: &str,
		thread: VendorThread,
		addressed: bool,
		event: PostEvent,
	) -> Result<Change> {
		PostArrival {
			product: Matrix::ID.into(),
			account: self.0.account().clone(),
			thread,
			event,
			addressed,
		}
		.into_change(MatrixIds::post(id)?.into())
		.xok()
	}
}

impl ProductProvider for MatrixPosts {
	fn id(&self) -> &'static str { Matrix::ID }
	fn describe(&self) -> String { format!("{} posts", self.0.describe()) }
}

impl ChangeFeedProvider for MatrixPosts {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Lists => {
				Some("no call lists what was said in every room")
			}
			ChangeAbility::Acknowledges => {
				Some("a sync goes on from where it is told, confirming nothing")
			}
			ChangeAbility::Removals
			| ChangeAbility::Waits
			| ChangeAbility::PollsBesideHook => None,
		}
	}

	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }

	fn scope(&self) -> Reply<SmolStr> {
		let link = self.0.clone();
		Box::pin(async move { link.me().await })
	}

	fn interval(&self) -> Duration { Duration::from_secs(60) }

	/// From now, by a first sync of no room at all.
	fn start(&self) -> Reply<ChangeCursor> {
		let link = self.0.clone();
		Box::pin(async move {
			let nowhere = MatrixLink::filter(json!({ "rooms": [] }));
			let sync = link.sync(nowhere, None, Duration::ZERO).await?;
			ChangeCursor::new(sync.next_batch).xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			let since = cursor.as_str();
			let sync = this.0.sync(Self::filter(), Some(since), Duration::ZERO);
			let sync = match sync.await {
				// no page says how a place no longer known is refused, so any
				// refusal of the request itself is read as that
				Err(err)
					if err
						.downcast_ref::<ApiError>()
						.is_some_and(|err| err.failure.status == 400) =>
				{
					return ChangePoll::Expired.xok();
				}
				sync => sync?,
			};
			// another room may be a direct one
			if !sync.account_data.events.is_empty() {
				this.0.forget_rooms();
			}
			let mut changes = Vec::new();
			for (room, joined) in sync.rooms.join {
				changes.extend(this.changes_of(&room, joined, since).await?);
			}
			for room in sync.rooms.invite.keys() {
				info!(
					"{} is asked into a room, which `matrix/invites` lists: \
					 `{room}`",
					this.0.describe()
				);
			}
			ChangePoll::last(changes, ChangeCursor::new(sync.next_batch)).xok()
		})
	}

	/// What it answers with is asked for again by the next poll.
	fn wait(&self, cursor: ChangeCursor) -> Reply {
		let link = self.0.clone();
		Box::pin(async move {
			let told = async {
				link.sync(Self::filter(), Some(cursor.as_str()), Self::HELD)
					.await?;
				OK
			};
			let given_up = async {
				time_ext::sleep(Self::LONGEST).await;
				OK
			};
			future::or(told, given_up).await
		})
	}
}
