//! What an account does with an invitation, no contract having a word for one.
use crate::client::*;
use crate::link::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The rooms the account is asked into, which it reads nothing of until it
/// joins.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MatrixInvites(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let invites = ProductMount::own_of::<MatrixLink>(&cx.caller)
		.await?
		.invites()
		.await?;
	MediaBytes::serialize(MediaType::Json, &invites)
}

/// Join a room, everybody in it seeing that the account did, and answer its
/// thread.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MatrixJoin(
	/// A thread of `matrix/invites`, or a room anybody may join by its address,
	/// ie `#beds:example.org`.
	#[param]
	room: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let joined = ProductMount::own_of::<MatrixLink>(&cx.caller)
		.await?
		.join(&room)
		.await?;
	MediaBytes::serialize(MediaType::Json, &joined)
}

/// Leave a room, or refuse to join one.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MatrixLeave(
	/// Its thread, as `matrix/invites` or `vendor-threads/list` has it.
	#[param(path)]
	thread: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result {
	ProductMount::own_of::<MatrixLink>(&cx.caller)
		.await?
		.leave(&VendorThreadId::parse(&thread)?)
		.await
}

impl MatrixJoin {
	/// Which room would be joined, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let room = Verb::argument(&cx.input, "room")?;
		let link = ProductMount::own_of::<MatrixLink>(&cx.caller).await?;
		let address = MatrixLink::address(&room)?;
		let invite = link.invite_to(&address).await?;
		match invite {
			Some(invite) => format!(
				"`{}`, joining the room {}`{}` asks `{}` into",
				link.account(),
				match &invite.name {
					Some(name) => format!("`{name}` "),
					None => default(),
				},
				match &invite.from {
					Some(from) => MatrixIds::user(from)?,
					None => "somebody".into(),
				},
				link.account(),
			),
			None => format!(
				"`{}`, joining the room `{address}`, which did not ask it",
				link.account()
			),
		}
		.xok()
	}
}

impl MatrixLeave {
	/// Which room would be left, for whoever is asked to consent to it.
	pub(crate) async fn describe(cx: ActionContext<Request>) -> Result<String> {
		let thread = Verb::argument(&cx.input, "thread")?;
		let MatrixPlace { room, .. } =
			MatrixIds::place(&VendorThreadId::parse(&thread)?)?;
		let link = ProductMount::own_of::<MatrixLink>(&cx.caller).await?;
		if link.joined().await?.contains(&room) {
			let name = link.room(&room).await?.thread.name.unwrap_or(room);
			return format!("`{}`, leaving the room `{name}`", link.account())
				.xok();
		}
		format!("`{}`, refusing to join `{room}`", link.account()).xok()
	}
}

impl MatrixLink {
	/// Every invitation waiting, by
	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3sync>.
	pub async fn invites(&self) -> Result<Vec<MatrixInvite>> {
		let nothing = json!({ "not_types": ["*"] });
		let filter = Self::filter(json!({
			"state": nothing, "timeline": nothing,
		}));
		let me = self.me().await?;
		self.sync(filter, None, Duration::ZERO)
			.await?
			.rooms
			.invite
			.iter()
			.map(|(room, invited)| MatrixInvite::read(room, invited, &me))
			.collect()
	}

	async fn invite_to(&self, room: &str) -> Result<Option<MatrixInvite>> {
		self.invites()
			.await?
			.into_iter()
			.find(|invite| {
				MatrixIds::place(&invite.thread)
					.is_ok_and(|place| place.room == room)
			})
			.xok()
	}

	/// A room by its id, by its address or by its thread, as a join takes it.
	fn address(room: &str) -> Result<SmolStr> {
		match room.starts_with(['!', '#']) {
			true => SmolStr::new(room).xok(),
			false => {
				MatrixIds::place(&VendorThreadId::parse(room)?)?.room.xok()
			}
		}
	}

	/// By <https://spec.matrix.org/latest/client-server-api/#post_matrixclientv3joinroomidoralias>.
	pub async fn join(&self, room: &str) -> Result<VendorThread> {
		#[derive(Deserialize)]
		struct Joined {
			room_id: SmolStr,
		}
		// 1. whom it is a conversation with, which the invitation alone says
		//    and is gone once it is taken. One kept of a room not joined after
		//    all is nobody's
		let address = Self::address(room)?;
		let invite = self.invite_to(&address).await?;
		if let Some(invite) = invite.filter(|invite| invite.direct)
			&& let Some(from) = invite.from
		{
			self.set_direct(&MatrixIds::user(&from)?, &address).await?;
		}
		// 2. a room joined twice is joined
		let url = self.client().client_url("v3", &["join", &address]);
		let request = Request::post(url).with_json_body(&json!({}))?;
		let joined = match address.starts_with('!') {
			true => {
				self.client().settle("join", request).await?;
				address
			}
			false => {
				let resend = Resend::Keyed {
					until: Timestamp::now() + Duration::from_secs(60),
				};
				self.client()
					.call::<Joined>("join", request, resend)
					.await?
					.room_id
			}
		};
		// 3. it is joined, whatever is known of it
		match self.room(&joined).await {
			Ok(room) => room.thread,
			Err(err) => {
				warn!("a room was joined that will not say what it is: {err}");
				VendorThread {
					id: MatrixIds::thread(&joined, None)?,
					name: None,
					kind: VendorThreadKind::Unknown("room".into()),
				}
			}
		}
		.xok()
	}

	/// By <https://spec.matrix.org/latest/client-server-api/#post_matrixclientv3roomsroomidleave>,
	/// a room the account is not in, nor asked into, being left.
	pub async fn leave(&self, thread: &VendorThreadId) -> Result {
		let MatrixPlace { room, .. } = MatrixIds::place(thread)?;
		let url = self.client().client_url("v3", &["rooms", &room, "leave"]);
		let request = Request::post(url).with_json_body(&json!({}))?;
		match self.client().settle("leave", request).await {
			Err(err)
				if MatrixClient::is_kind(&err, ApiFailureKind::Forbidden) =>
			{
				if self.joined().await?.contains(&room)
					|| self.invite_to(&room).await?.is_some()
				{
					return Err(err);
				}
			}
			answer => answer?,
		}
		self.forget_rooms();
		OK
	}
}
