//! [`HomeAssistantClient`], the requests of one home.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Map;
use serde_json::Value as Json;
use serde_json::json;

/// One home as one of its users asks it, which the verbs of [`HomeAssistant`]
/// act as.
///
/// Home Assistant's own guides to its API are at its developers' site. The
/// requests here are by the server that answers them, its package
/// [`homeassistant` 2026.12.3](https://pypi.org/project/homeassistant/2026.12.3/),
/// each cited by its file.
#[derive(Debug, Clone, Component)]
pub struct HomeAssistantClient {
	pub(crate) api: ApiClient,
	pub(crate) account: VendorAccount,
	/// What may be done, as [`HomeAssistant::actions`] has it.
	pub(crate) actions: Vec<SmolStr>,
}

impl ProductProvider for HomeAssistantClient {
	fn id(&self) -> &'static str { HomeAssistant::ID }
	fn describe(&self) -> String {
		format!("home_assistant {}", self.account.name())
	}
}

impl HomeAssistantClient {
	/// Asks for every room at once, by the functions of
	/// `homeassistant/helpers/template/extensions/areas.py`: no other request
	/// tells of a room.
	pub(crate) const ROOMS: &'static str = r#"{% set found = namespace(rooms=[]) %}{% for id in areas() %}{% set found.rooms = found.rooms + [{"id": id, "name": area_name(id), "things": area_entities(id) | list}] %}{% endfor %}{{ found.rooms | to_json }}"#;

	/// How long back or on is told of where nobody says.
	const DAY: Duration = Duration::from_secs(24 * 60 * 60);

	async fn read<T: serde::de::DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// Every thing its user may see, by `APIStatesView` of
	/// `homeassistant/components/api/__init__.py`, which has no pages.
	pub(crate) async fn states(&self) -> Result<Vec<WireState>> {
		self.read("read things", Request::get("states")).await
	}

	/// The things of a kind, of a room and with `name` within their name or id,
	/// where each is asked for.
	pub(crate) async fn things(
		&self,
		kind: Option<&str>,
		name: Option<&str>,
		room: Option<&str>,
	) -> Result<Vec<HomeThing>> {
		let name = name.map(str::to_lowercase);
		let room = match room {
			Some(room) => {
				self.find_room("read things", room).await?.things.xsome()
			}
			None => None,
		};
		self.states()
			.await?
			.iter()
			.map(HomeThing::from)
			.filter(|thing| {
				kind.is_none_or(|kind| HomeId::kind(&thing.id) == kind)
					&& name.as_ref().is_none_or(|name| {
						thing.name.to_lowercase().contains(name)
							|| thing.id.contains(name.as_str())
					}) && room
					.as_ref()
					.is_none_or(|things| things.contains(&thing.id))
			})
			.collect::<Vec<_>>()
			.xok()
	}

	/// By `APIEntityStateView` of the same.
	pub(crate) async fn thing(&self, id: &str) -> Result<HomeThingDetails> {
		self.state(id).await.map(HomeThingDetails::from)
	}

	async fn state(&self, id: &str) -> Result<WireState> {
		const ACTION: &str = "read thing";
		Self::check_id(ACTION, id)?;
		let path = Url::from("states").push(id);
		self.read(ACTION, Request::get(path)).await
	}

	/// `id`, which is there and of one of `kinds`.
	async fn state_of(&self, id: &str, kinds: &[&str]) -> Result<WireState> {
		if !kinds.contains(&HomeId::kind(id)) {
			return Err(Self::invalid(
				"read thing",
				format!("`{id}` is no `{}`", kinds.join("` or `")),
			));
		}
		self.state(id).await
	}

	/// Every room, by `APITemplateView` of the same, which only an
	/// administrator may ask.
	pub(crate) async fn rooms(&self) -> Result<Vec<HomeRoom>> {
		let request = Request::post("template")
			.with_json_body(&json!({"template": Self::ROOMS}))?;
		self.read("read rooms", request).await
	}

	/// The room of this id or name, `action` being what it is wanted for.
	pub(crate) async fn find_room(
		&self,
		action: &'static str,
		room: &str,
	) -> Result<HomeRoom> {
		Self::room_of(action, &self.rooms().await?, room)
	}

	pub(crate) fn room_of(
		action: &'static str,
		rooms: &[HomeRoom],
		room: &str,
	) -> Result<HomeRoom> {
		rooms
			.iter()
			.find(|known| known.id == room)
			.or_else(|| {
				rooms.iter().find(|known| {
					known.name.to_lowercase() == room.to_lowercase()
				})
			})
			.cloned()
			.ok_or_else(|| {
				Self::failure(
					action,
					ApiFailureKind::NotFound,
					format!("no room is called `{room}`"),
				)
			})
	}

	/// Everything the home can be asked to do that may be here, by
	/// `APIServicesView` of the same.
	pub(crate) async fn actions(
		&self,
		kind: Option<&str>,
	) -> Result<Vec<HomeAction>> {
		let mut actions = Vec::new();
		for domain in self.domains().await? {
			if kind.is_none_or(|kind| domain.domain == kind) {
				actions.extend(domain.into_actions()?);
			}
		}
		actions.retain(|action| self.allows(&action.id));
		actions.sort_by(|one, other| one.id.cmp(&other.id));
		actions.xok()
	}

	/// Everything the home can be asked to do, by kind, whatever may be done
	/// here.
	pub(crate) async fn domains(&self) -> Result<Vec<WireDomain>> {
		self.read("read actions", Request::get("services")).await
	}

	/// Whether the tag lets `action` be done.
	pub(crate) fn allows(&self, action: &str) -> bool {
		self.actions.is_empty()
			|| self.actions.iter().any(|allowed| {
				*allowed == action || *allowed == HomeId::kind(action)
			})
	}

	/// What `id` was between two times, by `HistoryPeriodView` of
	/// `homeassistant/components/history/__init__.py`, asked for no more than
	/// states and times. What it said again unchanged is left out.
	pub(crate) async fn history(
		&self,
		id: &str,
		since: Option<Timestamp>,
		until: Option<Timestamp>,
	) -> Result<Vec<HomeMoment>> {
		const ACTION: &str = "read history";
		Self::check_id(ACTION, id)?;
		let until = until.unwrap_or_else(Timestamp::now);
		let since = since.unwrap_or(until - Self::DAY);
		Self::check_order(ACTION, since, until)?;
		let path = Url::from("history/period").push(since.format_iso8601());
		let request = Request::get(path)
			.with_param("filter_entity_id", id)
			.with_param("end_time", &until.format_iso8601())
			.with_param("minimal_response", "1")
			.with_param("no_attributes", "1");
		let mut told =
			self.read::<Vec<Vec<WireMoment>>>(ACTION, request).await?;
		let mut moments = Vec::<HomeMoment>::new();
		for moment in told.pop().unwrap_or_default() {
			if moments
				.last()
				.is_none_or(|before| before.state != moment.state)
			{
				moments.push(HomeMoment {
					state: moment.state,
					since: moment.last_changed,
				});
			}
		}
		moments.xok()
	}

	/// What a camera sees now, or the picture an image is, by `CameraImageView`
	/// of `homeassistant/components/camera/__init__.py` and `ImageView` of
	/// `homeassistant/components/image/__init__.py`.
	pub(crate) async fn picture(&self, id: &str) -> Result<MediaBytes> {
		const ACTION: &str = HomeAssistantReader::PICTURE;
		Self::check_id(ACTION, id)?;
		let path = match HomeId::kind(id) {
			"camera" => "camera_proxy",
			"image" => "image_proxy",
			_ => {
				return Err(Self::invalid(
					ACTION,
					format!("`{id}` is no `camera` or `image`"),
				));
			}
		};
		let request = Request::get(Url::from(path).push(id));
		let answer = self.api.send(ACTION, request, Resend::Safe).await?;
		let media_type = answer
			.headers
			.first_raw("content-type")
			.map(MediaType::from_content_type)
			.unwrap_or(MediaType::Bytes);
		MediaBytes::new(media_type, answer.body).xok()
	}

	/// By `weather.get_forecasts` of
	/// `homeassistant/components/weather/services.py`.
	pub(crate) async fn forecast(
		&self,
		id: &str,
		by: Option<&str>,
	) -> Result<HomeForecast> {
		const ACTION: &str = "read forecast";
		const EACH: [&str; 3] = ["daily", "hourly", "twice_daily"];
		let by = by.unwrap_or(EACH[0]);
		if !EACH.contains(&by) {
			return Err(Self::invalid(
				ACTION,
				format!("a forecast is `{}`, not `{by}`", EACH.join("`, `")),
			));
		}
		// its units, and that it is there, which the action never says
		let thing = self.state_of(id, &["weather"]).await?;
		let forecast = self
			.answer(ACTION, "weather.get_forecasts", id, json!({"type": by}))
			.await?;
		HomeForecast {
			units: thing
				.attributes
				.into_iter()
				.filter(|(name, _)| name.ends_with("_unit"))
				.collect(),
			forecast: Self::list(ACTION, id, forecast, "forecast")?,
		}
		.xok()
	}

	/// The items of a list, by `todo.get_items` of
	/// `homeassistant/components/todo/services.py`.
	pub(crate) async fn items(
		&self,
		id: &str,
		is_done: Option<bool>,
	) -> Result<Vec<HomeItem>> {
		const ACTION: &str = "read items";
		self.state_of(id, &["todo"]).await?;
		// all are asked for, a `status` sent passing over what has none
		let items =
			self.answer(ACTION, "todo.get_items", id, json!({})).await?;
		Self::list::<WireItem>(ACTION, id, items, "items")?
			.into_iter()
			.map(HomeItem::from)
			.filter(|item| is_done.is_none_or(|done| item.is_done == done))
			.collect::<Vec<_>>()
			.xok()
	}

	/// The events of a calendar that are on between two times, by
	/// `CalendarEventView` of `homeassistant/components/calendar/__init__.py`.
	pub(crate) async fn events(
		&self,
		id: &str,
		since: Option<Timestamp>,
		until: Option<Timestamp>,
	) -> Result<Vec<HomeEvent>> {
		const ACTION: &str = "read events";
		let since = since.unwrap_or_else(Timestamp::now);
		let until = until.unwrap_or(since + Self::DAY * 7);
		Self::check_order(ACTION, since, until)?;
		// one that is not there is refused as a bad request is
		self.state_of(id, &["calendar"]).await?;
		let request = Request::get(Url::from("calendars").push(id))
			.with_param("start", &since.format_iso8601())
			.with_param("end", &until.format_iso8601());
		self.read::<Vec<WireEvent>>(ACTION, request)
			.await?
			.into_iter()
			.map(HomeEvent::from)
			.collect::<Vec<_>>()
			.xok()
	}

	/// What a service that only answers says of `id`.
	async fn answer(
		&self,
		action: &'static str,
		service: &str,
		id: &str,
		mut data: Json,
	) -> Result<Json> {
		data["entity_id"] = id.into();
		let request = Self::ask(service, &data, true)?;
		self.read::<WireAnswered>(action, request)
			.await?
			.service_response
			.get_mut(id)
			.map(Json::take)
			.unwrap_or_default()
			.xok()
	}

	/// By `APIDomainServicesView` of
	/// `homeassistant/components/api/__init__.py`, which refuses one that
	/// answers nothing and is asked to, and one that only answers and is not.
	pub(crate) fn ask(id: &str, data: &Json, answers: bool) -> Result<Request> {
		let (kind, name) = id
			.split_once('.')
			.ok_or_else(|| bevyhow!("`{id}` is no action"))?;
		let request =
			Request::post(Url::from("services").push(kind).push(name))
				.with_json_body(data)?;
		match answers {
			true => request.with_param("return_response", "1"),
			false => request,
		}
		.xok()
	}

	fn list<T: serde::de::DeserializeOwned>(
		action: &'static str,
		id: &str,
		mut answer: Json,
		name: &str,
	) -> Result<Vec<T>> {
		let Some(list) = answer.get_mut(name).map(Json::take) else {
			return Err(Self::invalid(
				action,
				format!("the answer has nothing of `{id}`"),
			));
		};
		serde_json::from_value::<Vec<T>>(list)?.xok()
	}

	pub(crate) fn check_id(action: &'static str, id: &str) -> Result {
		match HomeId::is_valid(id) {
			true => OK,
			false => Err(Self::invalid(
				action,
				format!("`{id}` is no id, ie `light.kitchen`"),
			)),
		}
	}

	fn check_order(
		action: &'static str,
		since: Timestamp,
		until: Timestamp,
	) -> Result {
		match since < until {
			true => OK,
			false => Err(Self::invalid(
				action,
				format!(
					"{} is not before {}",
					since.format_iso8601(),
					until.format_iso8601()
				),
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
			product: HomeAssistant::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}

/// What an action answers where it is asked to.
#[derive(Deserialize)]
pub(crate) struct WireAnswered {
	#[serde(default)]
	pub changed_states: Vec<WireState>,
	pub service_response: Map<String, Json>,
}
