//! [`MatrixLink`], what the parts of a [`Matrix`] tag share.
use crate::markup::*;
use crate::prelude::*;
use crate::reader::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::OnceLock;

/// One account's client and what it has learned of its rooms, shared by the
/// handle, the feed and the verbs of its tag.
#[derive(Clone, Component)]
pub(crate) struct MatrixLink {
	client: MatrixClient,
	account: SmolStr,
	me: Arc<OnceLock<SmolStr>>,
	known: Arc<Mutex<MatrixKnown>>,
}

#[derive(Default)]
struct MatrixKnown {
	/// By id.
	rooms: HashMap<SmolStr, MatrixRoom>,
	/// What each person calls themselves in each room.
	names: HashMap<(SmolStr, SmolStr), SmolStr>,
	/// Everybody joined or invited to each room asked of, by id, with their
	/// name, which tells two of one name apart.
	rosters: HashMap<SmolStr, BTreeMap<SmolStr, SmolStr>>,
}

/// A room the account is in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MatrixRoom {
	pub thread: VendorThread,
	/// The room it goes on as.
	pub replacement: Option<SmolStr>,
	pub is_talk: bool,
}

impl MatrixLink {
	/// What a message that is encrypted reads as.
	const ENCRYPTED: &'static str = "[an encrypted message, not read here]";

	pub fn new(client: MatrixClient, account: impl Into<SmolStr>) -> Self {
		Self {
			client,
			account: account.into(),
			me: default(),
			known: default(),
		}
	}

	pub fn client(&self) -> &MatrixClient { &self.client }
	pub fn account(&self) -> &SmolStr { &self.account }
	pub fn describe(&self) -> String { format!("matrix `{}`", self.account) }

	fn known(&self) -> MutexGuard<'_, MatrixKnown> {
		self.known.lock().unwrap_or_else(|held| held.into_inner())
	}

	/// The account's own id, asked for once a run.
	pub async fn me(&self) -> Result<SmolStr> {
		if let Some(me) = self.me.get() {
			return me.clone().xok();
		}
		let me = self.client.user_id().await?;
		self.me.get_or_init(|| me).clone().xok()
	}

	// ---- asking ----

	/// Read what is of a room, a refusal being that the account is not in it:
	/// no server says whether there is such a room.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
	) -> Result<T> {
		self.client
			.call(action, request, Resend::Safe)
			.await
			.map_err(|err| match err.downcast_ref::<ApiError>() {
				Some(refused)
					if refused.failure.code == MatrixReader::FORBIDDEN =>
				{
					let mut refused = refused.clone();
					refused.failure.kind = ApiFailureKind::NotFound;
					refused.into()
				}
				_ => err,
			})
	}

	/// The content of one piece of a room's state, `None` where it has none.
	pub async fn state(
		&self,
		room: &str,
		kind: &str,
		key: &str,
	) -> Result<Option<Json>> {
		let mut segments = vec!["rooms", room, "state", kind];
		if !key.is_empty() {
			segments.push(key);
		}
		let request = Request::get(self.client.client_url("v3", &segments));
		match self.read::<Json>("read state", request).await {
			Ok(content) => Some(content).xok(),
			// said of a state there is none of, and of no room
			Err(err)
				if err
					.downcast_ref::<ApiError>()
					.is_some_and(|err| err.failure.code == "M_NOT_FOUND") =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	pub async fn event(&self, room: &str, event: &str) -> Result<MatrixEvent> {
		let url = self
			.client
			.client_url("v3", &["rooms", room, "event", event]);
		self.read("read event", Request::get(url)).await
	}

	/// Ask [`sync`](https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3sync)
	/// what is new `since`, `held` until something is.
	pub async fn sync(
		&self,
		filter: Json,
		since: Option<&str>,
		held: Duration,
	) -> Result<MatrixSync> {
		let mut request = Request::get(self.client.client_url("v3", &["sync"]))
			.with_param("filter", &filter.to_string())
			.with_param("timeout", &held.as_millis().to_string())
			// else asking shows the account as there
			.with_param("set_presence", "offline");
		if let Some(since) = since {
			request = request.with_param("since", since);
		}
		self.client.call("sync", request, Resend::Safe).await
	}

	/// A filter for all [`Self::sync`] tells but what `room` picks.
	pub fn filter(room: Json) -> Json {
		let nothing = || json!({ "not_types": ["*"] });
		let mut filter = json!({
			"presence": nothing(),
			"account_data": { "types": ["m.direct"] },
			"room": { "account_data": nothing(), "ephemeral": nothing() },
		});
		for (key, held) in room.as_object().into_iter().flatten() {
			filter["room"][key] = held.clone();
		}
		filter
	}

	/// Which rooms the account is in, by their ids alone.
	pub async fn joined(&self) -> Result<Vec<SmolStr>> {
		#[derive(Deserialize)]
		struct Joined {
			joined_rooms: Vec<SmolStr>,
		}
		let url = self.client.client_url("v3", &["joined_rooms"]);
		self.client
			.call::<Joined>("joined rooms", Request::get(url), Resend::Safe)
			.await?
			.joined_rooms
			.xok()
	}

	// ---- rooms ----

	/// The rooms the account is in, or `only` one of them.
	pub async fn rooms(&self, only: Option<&str>) -> Result<Vec<MatrixRoom>> {
		// 1. what each is, the newest event among it being of its state too
		let kinds = MatrixRoomState::KINDS
			.into_iter()
			.chain([MatrixEvent::MEMBER])
			.collect::<Vec<_>>();
		let mut filter = json!({
			"state": { "types": kinds, "lazy_load_members": true },
			"timeline": { "types": kinds, "limit": 1 },
		});
		if let Some(room) = only {
			filter["rooms"] = json!([room]);
		}
		let sync = self
			.sync(Self::filter(filter), None, Duration::ZERO)
			.await?;

		// 2. which of them are with one person
		let direct = MatrixEvent::DIRECT;
		let direct = sync
			.account_data
			.events
			.iter()
			.find(|event| event["type"] == direct)
			.map(|event| Self::direct_rooms(&event["content"]))
			.unwrap_or_default();

		// 3. each as the contract has it
		let mut rooms = Vec::new();
		for (id, joined) in &sync.rooms.join {
			let events = MatrixEvent::all(&joined.state.events)
				.chain(MatrixEvent::all(&joined.timeline.events));
			let state = MatrixRoomState::read(events);
			let room = MatrixRoom {
				thread: VendorThread {
					id: MatrixIds::thread(id, None)?,
					name: state.title(&joined.summary),
					kind: state.kind(direct.contains(id)),
				},
				is_talk: state.is_talk(),
				replacement: state.replacement,
			};
			let mut known = self.known();
			known.rooms.insert(id.clone(), room.clone());
			for (user, name) in state.members {
				known.names.insert((id.clone(), user), name);
			}
			rooms.push(room);
		}
		rooms.xok()
	}

	/// Every room in `m.direct`, whoever it is with.
	fn direct_rooms(content: &Json) -> HashSet<SmolStr> {
		content
			.as_object()
			.into_iter()
			.flat_map(|people| people.values())
			.flat_map(|rooms| rooms.as_array().into_iter().flatten())
			.filter_map(Json::as_str)
			.map(SmolStr::new)
			.collect()
	}

	/// One room the account is in, asked for once until it changes.
	pub async fn room(&self, room: &str) -> Result<MatrixRoom> {
		let held = self.known().rooms.get(room).cloned();
		if let Some(held) = held {
			return held.xok();
		}
		self.rooms(Some(room))
			.await?
			.into_iter()
			.next()
			.ok_or_else(|| {
				ApiError {
					product: Matrix::ID.into(),
					action: "sync".into(),
					failure: ApiFailure::new(
						ApiFailureKind::NotFound,
						"the account is in no such room",
					),
				}
				.into()
			})
	}

	/// Take in whom a member event of `room` names.
	pub fn learn_name(&self, room: &str, event: &MatrixEvent) {
		if event.kind == MatrixEvent::MEMBER
			&& let Some(user) = event.state_key.clone()
		{
			let name = MatrixRoomState::member_name(&user, &event.content);
			self.known().names.insert((room.into(), user), name);
		}
	}

	/// Take in a change of what `room` is, its name made of theirs too.
	pub fn learn(&self, room: &str, event: &MatrixEvent) {
		if event.state_key.is_some() {
			self.learn_name(room, event);
			self.learn_member(room, event);
			self.known().rooms.remove(room);
		}
	}

	/// Take in who came to `room` or left it, where all in it are known.
	fn learn_member(&self, room: &str, event: &MatrixEvent) {
		if event.kind == MatrixEvent::MEMBER
			&& let Some(user) = &event.state_key
			&& let Some(roster) = self.known().rosters.get_mut(room)
		{
			match Self::is_member(&event.content) {
				true => {
					let name =
						MatrixRoomState::member_name(user, &event.content);
					roster.insert(user.clone(), name);
				}
				false => {
					roster.remove(user);
				}
			}
		}
	}

	/// Whether a member event's `content` has its user joined or invited.
	fn is_member(content: &Json) -> bool {
		matches!(content["membership"].as_str(), Some("join" | "invite"))
	}

	/// Ask who is in `room` again, ie once some of who came and went were
	/// missed.
	pub fn forget_members(&self, room: &str) {
		self.known().rosters.remove(room);
	}

	/// Ask for every room again, ie once another is a direct one.
	pub fn forget_rooms(&self) { self.known().rooms.clear(); }

	// ---- people ----

	/// Ask who is in `room`, keeping all joined or invited, and answer those
	/// joined, by
	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3roomsroomidmembers>.
	pub async fn joined_members(&self, room: &str) -> Result<Vec<SmolStr>> {
		#[derive(Deserialize)]
		struct Members {
			chunk: Vec<Json>,
		}
		let url = self.client.client_url("v3", &["rooms", room, "members"]);
		let request = Request::get(url).with_param("not_membership", "leave");
		let found = self.read::<Members>("members", request).await?;
		let mut joined = Vec::new();
		let mut roster = BTreeMap::new();
		for event in MatrixEvent::all(&found.chunk) {
			let Some(user) = event.state_key else {
				continue;
			};
			if !Self::is_member(&event.content) {
				continue;
			}
			if event.content["membership"] == "join" {
				joined.push(user.clone());
			}
			let name = MatrixRoomState::member_name(&user, &event.content);
			roster.insert(user, name);
		}
		self.known().rosters.insert(room.into(), roster);
		joined.xok()
	}

	/// What `user` is shown as in `room`.
	pub async fn name(&self, room: &str, user: &str) -> Result<SmolStr> {
		let is_known = self.known().rosters.contains_key(room);
		// a room that will not list its people tells none of them apart
		if !is_known
			&& let Err(err) = self.joined_members(room).await
			&& !MatrixClient::is_absent(&err)
		{
			return Err(err);
		}
		let name = self.own_name(room, user).await?;
		match self.known().rosters.get(room) {
			Some(roster) => MatrixRoomState::told_apart(roster, user, &name),
			None => name,
		}
		.xok()
	}

	/// What `user` calls themselves in `room`.
	async fn own_name(&self, room: &str, user: &str) -> Result<SmolStr> {
		let key = (SmolStr::new(room), SmolStr::new(user));
		let held = {
			let known = self.known();
			known
				.rosters
				.get(room)
				.and_then(|roster| roster.get(user))
				.or_else(|| known.names.get(&key))
				.cloned()
		};
		if let Some(held) = held {
			return held.xok();
		}
		// somebody who has left is still whoever they were
		let content = self
			.state(room, MatrixEvent::MEMBER, user)
			.await?
			.unwrap_or_default();
		let name = MatrixRoomState::member_name(user, &content);
		self.known().names.insert(key, name.clone());
		name.xok()
	}

	pub async fn actor(&self, room: &str, user: &str) -> Result<ThreadActor> {
		let kind = match user == self.me().await? {
			true => ThreadActorKind::Agent,
			false => ThreadActorKind::User,
		};
		let name = self.name(room, user).await?;
		ThreadActor::new_with_id(MatrixIds::actor(user)?, name.as_str(), kind)
			.xok()
	}

	// ---- direct rooms ----

	fn direct_url(&self, me: &str) -> Url {
		let kind = MatrixEvent::DIRECT;
		self.client
			.client_url("v3", &["user", me, "account_data", kind])
	}

	/// The rooms the account has as its conversations with each person, by
	/// <https://spec.matrix.org/latest/client-server-api/#mdirect>.
	pub async fn direct(&self) -> Result<Json> {
		let request = Request::get(self.direct_url(&self.me().await?));
		let found = self
			.client
			.call("direct rooms", request, Resend::Safe)
			.await;
		match found {
			Err(err) if MatrixClient::is_absent(&err) => json!({}).xok(),
			found => found,
		}
	}

	/// Have `room` be a conversation with `user`, as every client then shows
	/// it.
	pub async fn set_direct(&self, user: &str, room: &str) -> Result {
		let mut direct = self.direct().await?;
		if !direct.is_object() {
			direct = json!({});
		}
		let mut rooms = direct[user].as_array().cloned().unwrap_or_default();
		if !rooms.iter().any(|held| held == room) {
			rooms.push(room.into());
			direct[user] = rooms.into();
			let request = Request::put(self.direct_url(&self.me().await?))
				.with_json_body(&direct)?;
			self.client.settle("set direct rooms", request).await?;
		}
		self.forget_rooms();
		OK
	}

	// ---- what is said ----

	/// `event` as what it says now, `None` where it says nothing.
	pub async fn post(
		&self,
		room: &str,
		event: &MatrixEvent,
	) -> Result<Option<VendorPost>> {
		self.post_of(room, event, event.latest()).await
	}

	/// `event` saying `content`.
	pub async fn post_of(
		&self,
		room: &str,
		event: &MatrixEvent,
		content: &Json,
	) -> Result<Option<VendorPost>> {
		if !event.is_said() {
			return None.xok();
		}
		let is_encrypted = event.kind == MatrixEvent::ENCRYPTED;
		let Some(said) = (match is_encrypted {
			true => MatrixSaid::words(Self::ENCRYPTED).xsome(),
			false => MatrixSaid::read(content, &self.me().await?),
		}) else {
			return None.xok();
		};
		let mut author = self.actor(room, &event.sender).await?;
		if said.is_notice {
			author = ThreadActor::new_with_id(
				author.id().clone(),
				author.name(),
				ThreadActorKind::Agent,
			);
		}
		VendorPost {
			id: MatrixIds::post(&event.event_id)?,
			text: match said.is_emote {
				true => format!("{} {}", author.name(), said.text),
				false => said.text,
			},
			author,
			files: said.files,
			sent: event.sent(),
			reply_to: event.answers().map(MatrixIds::post).transpose()?,
			thread: event
				.is_root()
				.then(|| MatrixIds::thread(room, Some(&event.event_id)))
				.transpose()?,
		}
		.xsome()
		.xok()
	}
}

/// What a message holds, by its
/// [kind](https://spec.matrix.org/latest/client-server-api/#mroommessage-msgtypes).
#[derive(Debug, Default, PartialEq)]
pub(crate) struct MatrixSaid {
	pub text: String,
	pub files: Vec<VendorFile>,
	/// Said by a program, which none may answer by itself.
	pub is_notice: bool,
	/// Its words are what its author does.
	pub is_emote: bool,
	pub mentions_me: bool,
}

impl MatrixSaid {
	pub fn words(text: &str) -> Self {
		Self {
			text: PostMarkup::plain(text).to_markdown(),
			..default()
		}
	}

	/// What `content` says, `None` where it is no message, or one between two
	/// devices.
	pub fn read(content: &Json, me: &str) -> Option<Self> {
		let kind = content["msgtype"].as_str()?;
		let body = content["body"].as_str()?;
		let words = || MatrixMarkup::read(content, me);
		match kind {
			"m.key.verification.request" => return None,
			"m.location" => {
				let place = content["geo_uri"].as_str().unwrap_or_default();
				Self::words(&format!("Location: {body} ({place})"))
			}
			"m.image" | "m.file" | "m.audio" | "m.video" => {
				// "If the filename is present, and its value is different
				// than body, then body is considered to be a caption"
				let name = content["filename"].as_str();
				let is_captioned = name.is_some_and(|name| name != body);
				let read = match is_captioned {
					true => words(),
					false => MatrixRead {
						mentions_me: words().mentions_me,
						..default()
					},
				};
				let info = &content["info"];
				let file = VendorFile {
					reference: content["url"].as_str().unwrap_or("").into(),
					name: Some(name.unwrap_or(body).into()),
					media_type: info["mimetype"]
						.as_str()
						.map(MediaType::from_content_type),
					size: info["size"].as_u64(),
				};
				// one encrypted has its address elsewhere, beside its key
				let (text, files) = match file.reference.is_empty() {
					true => {
						let line = file.line("which is encrypted");
						let line = PostMarkup::plain(line).to_markdown();
						let text = [read.markdown, line].join("\n\n");
						(text.trim().to_string(), Vec::new())
					}
					false => (read.markdown, vec![file]),
				};
				Self {
					text,
					files,
					mentions_me: read.mentions_me,
					..default()
				}
			}
			_ => {
				let read = words();
				Self {
					text: read.markdown,
					mentions_me: read.mentions_me,
					is_notice: kind == "m.notice",
					is_emote: kind == "m.emote",
					..default()
				}
			}
		}
		.xsome()
	}
}
