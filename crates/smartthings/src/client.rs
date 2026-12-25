//! [`SmartThingsHome`], the requests of one home.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde::de::DeserializeOwned;

/// One home, a location as SmartThings has it, which the verbs of
/// [`SmartThings`] act on.
///
/// Each request is by a page of
/// [its documentation](https://developer.smartthings.com/docs/service-integrations/api-overview)
/// or by its own
/// [`@smartthings/core-sdk` 9.0.1](https://www.npmjs.com/package/@smartthings/core-sdk/v/9.0.1),
/// cited by its file.
#[derive(Debug, Clone, Component)]
pub struct SmartThingsHome {
	pub(crate) api: ApiClient,
	pub(crate) tenant: TenantRef,
	pub(crate) account: SmolStr,
	/// What may be told to a thing, as [`SmartThings::commands`] has it.
	pub(crate) commands: Vec<SmolStr>,
	/// The scenes that may be run, as [`SmartThings::scenes`] has it.
	pub(crate) scenes: Vec<SmolStr>,
}

/// A list, by [API Overview](https://developer.smartthings.com/docs/service-integrations/api-overview).
#[derive(Deserialize)]
struct WireList<T> {
	items: Vec<T>,
	#[serde(default, rename = "_links")]
	links: Option<WireLinks>,
}

#[derive(Deserialize)]
struct WireLinks {
	#[serde(default)]
	next: Option<WireLink>,
	#[serde(default)]
	previous: Option<WireLink>,
}

#[derive(Deserialize)]
struct WireLink {
	href: String,
}

impl<T> WireList<T> {
	/// Whether it links a page to either side.
	fn has_link(&self) -> bool {
		self.links.as_ref().is_some_and(|links| {
			links.next.is_some() || links.previous.is_some()
		})
	}

	/// Where the next page is.
	fn next(&self) -> Option<String> {
		self.links
			.as_ref()?
			.next
			.as_ref()
			.map(|link| link.href.clone())
			.filter(|href| !href.is_empty())
	}
}

impl ProductProvider for SmartThingsHome {
	fn id(&self) -> &'static str { SmartThings::ID }
	fn describe(&self) -> String { format!("smartthings {:?}", self.tenant) }
}

impl SmartThingsHome {
	/// How many of what a thing told are asked for unless told.
	const EVENTS: u32 = 50;

	/// The version its own client asks for a device in, by
	/// `endpoint/devices.js`.
	const DEVICE: &'static str = "application/vnd.smartthings+json;v=20170916";

	/// Every item of a list, to its last page, each page asked for as the first
	/// was.
	pub(crate) async fn list<T: DeserializeOwned>(
		api: &ApiClient,
		action: &'static str,
		request: Request,
	) -> Result<Vec<T>> {
		let accept = request
			.headers()
			.first_raw("accept")
			.map_or_else(|| "application/json".into(), SmolStr::new);
		let mut page = api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WireList<T>>()?;
		let mut asked = Vec::new();
		let mut items = Vec::new();
		loop {
			let next = page.next();
			items.append(&mut page.items);
			let Some(next) = next else {
				return items.xok();
			};
			if asked.contains(&next) {
				return Err(Self::invalid(
					action,
					"its pages lead back to one before",
				));
			}
			let request = Request::get(Url::parse(&next)?)
				.with_header_raw("accept", &accept);
			asked.push(next);
			page = api
				.send(action, request, Resend::Safe)
				.await?
				.json::<WireList<T>>()?;
		}
	}

	/// `GET /devices` of this home, by `list` of `endpoint/devices.js`.
	pub(crate) async fn devices(
		&self,
		action: &'static str,
		narrow: impl FnOnce(Request) -> Request,
	) -> Result<Vec<WireDevice>> {
		let home = self.tenant.get().await?.id;
		let request = narrow(
			Request::get("devices")
				.with_header_raw("accept", Self::DEVICE)
				.with_param("locationId", &home),
		);
		Self::list(&self.api, action, request).await
	}

	/// The things that can do `can`, that are in a room and that have `name`
	/// in their name, where each is asked for.
	pub(crate) async fn things(
		&self,
		can: Option<&str>,
		name: Option<&str>,
		room: Option<&str>,
	) -> Result<Vec<SmartThing>> {
		const ACTION: &str = "read things";
		if let Some(can) = can {
			Self::check_capability(ACTION, can)?;
		}
		let name = name.map(str::to_lowercase);
		let room = match room {
			// an id asks for no list of rooms
			Some(room) if SmartThingsId::is_valid(room) => Some(room.into()),
			Some(room) => Some(self.find_room(ACTION, room).await?.id),
			None => None,
		};
		self.devices(ACTION, |request| {
			let request = request.with_param("includeHealth", "true");
			match can {
				Some(can) => request
					.with_param("capability", can)
					.with_param("includeStatus", "true"),
				None => request,
			}
		})
		.await?
		.iter()
		.map(|device| SmartThing {
			state: can.map(|can| device.state(can)).unwrap_or_default(),
			..device.into()
		})
		.filter(|thing| {
			name.as_ref()
				.is_none_or(|name| thing.name.to_lowercase().contains(name))
				&& (room.is_none() || thing.room == room)
		})
		.collect::<Vec<_>>()
		.xok()
	}

	pub(crate) async fn thing(&self, id: &str) -> Result<SmartThingDetails> {
		self.device("read thing", id, true)
			.await
			.map(SmartThingDetails::from)
	}

	/// `GET /devices/{id}`, by `get` of `endpoint/devices.js`, one in another
	/// home of its owner's being none of this one's.
	pub(crate) async fn device(
		&self,
		action: &'static str,
		id: &str,
		has_status: bool,
	) -> Result<WireDevice> {
		Self::check_id(action, id)?;
		let request = Request::get(Url::from("devices").push(id))
			.with_header_raw("accept", Self::DEVICE)
			.with_param("includeHealth", "true");
		let request = match has_status {
			true => request.with_param("includeStatus", "true"),
			false => request,
		};
		let device = self
			.api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WireDevice>()?;
		let home = self.tenant.get().await?.id;
		if device
			.location_id
			.as_ref()
			.is_some_and(|other| *other != home)
		{
			return Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("`{id}` is in another home"),
			));
		}
		device.xok()
	}

	/// `GET /locations/{id}/rooms`, by `endpoint/rooms.js`.
	pub(crate) async fn rooms(&self) -> Result<Vec<SmartThingsRoom>> {
		let home = self.tenant.get().await?.id;
		let path = Url::from("locations").push(home.as_str()).push("rooms");
		Self::list::<WireRoom>(&self.api, "read rooms", Request::get(path))
			.await?
			.into_iter()
			.map(SmartThingsRoom::from)
			.collect::<Vec<_>>()
			.xok()
	}

	async fn find_room(
		&self,
		action: &'static str,
		name: &str,
	) -> Result<SmartThingsRoom> {
		let mut found = self.rooms().await?;
		found.retain(|room| room.name.to_lowercase() == name.to_lowercase());
		Self::only(action, "room", name, found, |room| &room.id)
	}

	/// The scenes of the home that may be run, by
	/// [Scenes](https://developer.smartthings.com/docs/automations/scenes) and
	/// `endpoint/scenes.js`.
	pub(crate) async fn runnable(&self) -> Result<Vec<SmartThingsScene>> {
		let home = self.tenant.get().await?.id;
		Self::list::<WireScene>(
			&self.api,
			"read scenes",
			Request::get("scenes").with_param("locationId", &home),
		)
		.await?
		.into_iter()
		.map(SmartThingsScene::from)
		.filter(|scene| {
			self.scenes.is_empty()
				|| self
					.scenes
					.iter()
					.any(|named| *named == scene.id || *named == scene.name)
		})
		.collect::<Vec<_>>()
		.xok()
	}

	/// The scene of this id or name, among those that may be run.
	pub(crate) async fn find_scene(
		&self,
		action: &'static str,
		named: &str,
	) -> Result<SmartThingsScene> {
		let scenes = self.runnable().await?;
		let by_id = scenes.iter().find(|scene| scene.id == named).cloned();
		if let Some(scene) = by_id {
			return scene.xok();
		}
		let found = scenes
			.into_iter()
			.filter(|scene| scene.name.to_lowercase() == named.to_lowercase())
			.collect::<Vec<_>>();
		Self::only(action, "scene", named, found, |scene| &scene.id)
	}

	/// The one of `found`, which are all called `name`.
	fn only<T>(
		action: &'static str,
		what: &str,
		name: &str,
		mut found: Vec<T>,
		id: impl Fn(&T) -> &SmolStr,
	) -> Result<T> {
		match found.len() {
			1 => found.remove(0).xok(),
			0 => Err(Self::failure(
				action,
				ApiFailureKind::NotFound,
				format!("no {what} here is called `{name}`"),
			)),
			_ => {
				let ids = found.iter().map(id).cloned().collect::<Vec<_>>();
				Err(Self::invalid(
					action,
					format!(
						"several are called `{name}`, so say which by its id: \
						 `{}`",
						ids.join("`, `")
					),
				))
			}
		}
	}

	/// `GET /capabilities/{id}/{version}`, by `get` of
	/// `endpoint/capabilities.js`, 1 being the
	/// [only version there is](https://developer.smartthings.com/docs/devices/capabilities).
	pub(crate) async fn capability(
		&self,
		id: &str,
	) -> Result<SmartThingsCapability> {
		const ACTION: &str = "read capability";
		Self::check_capability(ACTION, id)?;
		let path = Url::from("capabilities").push(id).push("1");
		self.api
			.send(ACTION, Request::get(path), Resend::Safe)
			.await?
			.json::<WireCapability>()?
			.into_capability(id.into())
			.xok()
	}

	/// What a thing told, the latest first, by `endpoint/history.js`, which
	/// alone documents it. `before` is a [`SmartThingsHistory::next`].
	pub(crate) async fn history(
		&self,
		id: &str,
		limit: Option<u32>,
		before: Option<&str>,
	) -> Result<SmartThingsHistory> {
		const ACTION: &str = "read history";
		// one there is none of here would answer as one that told nothing
		self.device(ACTION, id, false).await?;
		let home = self.tenant.get().await?.id;
		let limit = limit.unwrap_or(Self::EVENTS);
		let mut request = Request::get("history/devices")
			.with_param("locationId", &home)
			.with_param("deviceId", id)
			.with_param("limit", &limit.to_string())
			// no page gives its default
			.with_param("oldestFirst", "false");
		if let Some(before) = before {
			let place = before.split_once(':').filter(|(epoch, hash)| {
				epoch.parse::<i64>().is_ok() && hash.parse::<i64>().is_ok()
			});
			let Some((epoch, hash)) = place else {
				return Err(Self::invalid(
					ACTION,
					format!("`{before}` is no `next` of a history"),
				));
			};
			request = request
				.with_param("pagingBeforeEpoch", epoch)
				.with_param("pagingBeforeHash", hash);
		}
		let told = self
			.api
			.send(ACTION, request, Resend::Safe)
			.await?
			.json::<WireList<WireActivity>>()?;
		// `endpoint/history.d.ts` calls the older page the previous one, where
		// `endpoint/history.js` offers a walk by `next`, so either link, or a
		// full page, is taken to say there may be more
		let has_more = told.items.len() >= limit as usize || told.has_link();
		let next = has_more
			.then(|| told.items.last())
			.flatten()
			.map(|last| SmolStr::from(format!("{}:{}", last.epoch, last.hash)));
		SmartThingsHistory {
			events: told
				.items
				.into_iter()
				.filter_map(WireActivity::into_event)
				.collect(),
			next,
		}
		.xok()
	}

	/// What a home is called to whoever consents to an act on it.
	pub(crate) async fn called(&self) -> Result<String> {
		let home = self.tenant.get().await?;
		// an app is told where it is and never what that is called
		match home.name == home.id {
			true => format!("the home of `{}`", self.account),
			false => format!("the home {:?} of `{}`", home.name, self.account),
		}
		.xok()
	}

	pub(crate) fn check_id(action: &'static str, id: &str) -> Result {
		match SmartThingsId::is_valid(id) {
			true => OK,
			false => Err(Self::invalid(
				action,
				format!("`{id}` is no id, as `smartthings/things` lists them"),
			)),
		}
	}

	/// A capability's id, a maker's own being beneath its name, ie
	/// `samsungce.doorState`.
	fn check_capability(action: &'static str, id: &str) -> Result {
		match SmartThings::is_capability(id) {
			true => OK,
			false => Err(Self::invalid(
				action,
				format!("`{id}` is nothing a thing can do, ie `switch`"),
			)),
		}
	}

	pub(crate) fn invalid(
		action: &'static str,
		message: impl Into<String>,
	) -> BevyError {
		Self::failure(action, ApiFailureKind::Invalid, message)
	}

	/// An error of this product's own kind, for what was never sent or not
	/// answered as it should be.
	pub(crate) fn failure(
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: SmartThings::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}
