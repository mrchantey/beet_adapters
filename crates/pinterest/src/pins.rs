//! The pins of an account: listed, searched, made with a link, saved and
//! counted.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::collections::BTreeMap;

/// The pins the account made or saved, all but the protected ones of
/// advertisements, or those of one board or section.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestPins(
	/// Of the board of this id alone, those others put on it with them.
	#[param]
	board: Option<SmolStr>,
	/// Of the section of this id alone, of `board` or else the tag's.
	#[param]
	section: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<PinterestClient>(&cx.caller).await?;
	let place = match (board, section) {
		(None, None) => PinPlace::Account,
		(Some(board), None) => PinPlace::Board(PinterestClient::id(&board)?),
		(board, Some(section)) => PinPlace::Section {
			board: client.board_or_own(board)?,
			section: PinterestClient::id(&section)?,
		},
	};
	let pins = client.pins(&place, page.map(PageCursor::new)).await?;
	MediaBytes::serialize(MediaType::Json, &pins)
}

/// One pin of the account's, or of a board shared with it, `null` where there
/// is none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestGetPin(
	/// Its id.
	#[param]
	pin: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let pin = ProductMount::own_of::<PinterestClient>(&cx.caller)
		.await?
		.pin(&PinterestClient::id(&pin)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &pin)
}

/// Search the account's own pins, secret ones among them. No call searches
/// Pinterest itself.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestSearch(
	/// Words of a pin's description.
	#[param]
	query: String,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let pins = ProductMount::own_of::<PinterestClient>(&cx.caller)
		.await?
		.search(&query, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &pins)
}

/// Pin a picture that is on the web, with the page it leads to. One in a file
/// is posted by `social/publish`, which takes no link.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestCreatePin(
	/// The picture's address, which Pinterest fetches it from.
	#[param]
	image: SmolStr,
	/// Where whoever opens the pin is led.
	#[param]
	link: Option<SmolStr>,
	/// Up to 100 characters.
	#[param]
	title: Option<String>,
	/// Up to 800 characters.
	#[param]
	description: Option<String>,
	/// What the picture shows, for whoever cannot see it, up to 500 characters.
	#[param]
	alt_text: String,
	/// The board's id, the tag's own by default.
	#[param]
	board: Option<SmolStr>,
	/// The id of a section of it.
	#[param]
	section: Option<SmolStr>,
	/// Names this act, so asking again makes one pin. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<PinterestClient>(&cx.caller).await?;
	let pin = PinterestNewPin {
		board: client.board_or_own(board)?,
		section: match section {
			Some(section) => Some(PinterestClient::id(&section)?),
			None => None,
		},
		image: Url::parse_absolute(&image)?,
		link: match link {
			Some(link) => Some(Url::parse_absolute(&link)?),
			None => None,
		},
		title: title.unwrap_or_default(),
		description: description.unwrap_or_default(),
		alt_text,
	};
	let made = client
		.create_pin(
			&client.receipts(&cx.caller),
			pin,
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &made)
}

/// Save a public pin, whoever made it, to a board of the account's.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestSavePin(
	/// Its id.
	#[param]
	pin: SmolStr,
	/// The board's id, the tag's own by default.
	#[param]
	board: Option<SmolStr>,
	/// The id of a section of it.
	#[param]
	section: Option<SmolStr>,
	/// Names this act, so asking again saves it once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let client = ProductMount::own_of::<PinterestClient>(&cx.caller).await?;
	let saved = client
		.save_pin(
			&client.receipts(&cx.caller),
			PinterestClient::id(&pin)?,
			client.board_or_own(board)?,
			match section {
				Some(section) => Some(PinterestClient::id(&section)?),
				None => None,
			},
			token.map_or_else(CallToken::mint, CallToken::new),
		)
		.await?;
	MediaBytes::serialize(MediaType::Json, &saved)
}

/// How often a pin was seen, opened and saved.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PinterestAnalytics(
	/// Its id.
	#[param]
	pin: SmolStr,
	/// Over how many days up to today, thirty by default and ninety at most.
	#[param]
	days: Option<u32>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let counted = ProductMount::own_of::<PinterestClient>(&cx.caller)
		.await?
		.counted(&PinterestClient::id(&pin)?, days.unwrap_or(30))
		.await?;
	MediaBytes::serialize(MediaType::Json, &counted)
}

/// Whose pins are listed.
#[derive(Debug, Clone, PartialEq)]
pub enum PinPlace {
	/// Every pin the account owns on whichever board, protected ones left out.
	Account,
	Board(SmolStr),
	Section {
		board: SmolStr,
		section: SmolStr,
	},
}

/// A pin. Pinterest names no address of the page it is on.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
pub struct PinterestPin {
	pub id: SmolStr,
	pub title: String,
	pub description: String,
	pub alt_text: String,
	/// Where it leads.
	pub link: Option<String>,
	pub board: Option<SmolStr>,
	pub section: Option<SmolStr>,
	pub created: Option<Timestamp>,
	/// The pin it was saved from.
	pub saved_from: Option<SmolStr>,
	/// Whether it is the account's, and not of another who pins to its board.
	pub is_own: Option<bool>,
}

impl From<WirePin> for PinterestPin {
	fn from(pin: WirePin) -> Self {
		Self {
			created: pin.created(),
			id: pin.id,
			title: pin.title.unwrap_or_default(),
			description: pin.description.unwrap_or_default(),
			alt_text: pin.alt_text.unwrap_or_default(),
			link: pin.link.filter(|link| !link.is_empty()),
			board: pin.board_id,
			section: pin.board_section_id,
			saved_from: pin.parent_pin_id,
			is_own: pin.is_owner,
		}
	}
}

/// A pin of a picture on the web.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PinterestNewPin {
	pub board: SmolStr,
	pub section: Option<SmolStr>,
	pub image: Url,
	pub link: Option<Url>,
	pub title: String,
	pub description: String,
	pub alt_text: String,
}

/// What Pinterest counted of a pin, each by its own name for it, ie `SAVE`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PinterestCounted {
	/// The first and the last day counted, in UTC.
	pub first_day: Date,
	pub last_day: Date,
	/// Over those days.
	pub period: BTreeMap<SmolStr, f64>,
	/// Since the pin was made.
	pub lifetime: BTreeMap<SmolStr, f64>,
}

impl PinterestClient {
	/// The most characters of each
	/// ([Create Pin](https://developers.pinterest.com/docs/api/v5/pins-create/)).
	pub(crate) const LONGEST_TITLE: usize = 100;
	pub(crate) const LONGEST_DESCRIPTION: usize = 800;
	pub(crate) const LONGEST_ALT: usize = 500;
	const LONGEST_LINK: usize = 2048;
	/// How far back a count goes, and what is counted of a pin of any kind
	/// ([Get Pin analytics](https://developers.pinterest.com/docs/api/v5/pins-analytics/)).
	const MOST_DAYS: u32 = 90;
	const METRICS: &'static str = "IMPRESSION,OUTBOUND_CLICK,PIN_CLICK,SAVE,\
		SAVE_RATE,TOTAL_COMMENTS,TOTAL_REACTIONS";
	pub(crate) const LOOK: &'static str =
		"look for it on the board, in `pinterest/pins`";

	fn pin_path(pin: &str) -> Url { Url::coerce("pins").push(pin) }

	/// A page of the pins of `place`
	/// ([List Pins](https://developers.pinterest.com/docs/api/v5/pins-list/),
	/// [on a board](https://developers.pinterest.com/docs/api/v5/boards-list_pins/),
	/// [of a section](https://developers.pinterest.com/docs/api/v5/board_sections-list_pins/)).
	pub async fn pins(
		&self,
		place: &PinPlace,
		page: Option<PageCursor>,
	) -> Result<Paged<PinterestPin>> {
		let path = match place {
			PinPlace::Account => Url::coerce("pins"),
			PinPlace::Board(board) => Self::board_path(board).push("pins"),
			PinPlace::Section { board, section } => Self::board_path(board)
				.push("sections")
				.push(section.as_str())
				.push("pins"),
		};
		self.page::<WirePin>("list pins", path, page)
			.await?
			.map(PinterestPin::from)
			.xok()
	}

	/// One pin, `None` where there is none of this id
	/// ([Get Pin](https://developers.pinterest.com/docs/api/v5/pins-get/)).
	pub async fn pin(&self, pin: &str) -> Result<Option<PinterestPin>> {
		self.find::<WirePin>("get pin", Self::pin_path(pin))
			.await?
			.map(PinterestPin::from)
			.xok()
	}

	/// [`pin`](Self::pin), one that is not there being an error.
	pub(crate) async fn get_pin(&self, pin: &str) -> Result<WirePin> {
		self.read("get pin", Self::pin_path(pin)).await
	}

	/// A page of the account's pins that `query` finds
	/// ([Search user's Pins](https://developers.pinterest.com/docs/api/v5/search_user_pins-list/)).
	pub async fn search(
		&self,
		query: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<PinterestPin>> {
		let path = Url::coerce("search/pins").with_param("query", query);
		self.cursor_page::<WirePin>("search pins", path, page)
			.await?
			.map(PinterestPin::from)
			.xok()
	}

	/// Make a pin, answered as Pinterest has it.
	pub(crate) async fn post(&self, pin: &NewPin) -> Result<WirePin> {
		self.create("create pin", Url::coerce("pins"), pin, Self::LOOK)
			.await
	}

	/// What is said of every pin the tag makes.
	pub(crate) fn disclosures(&self) -> Option<AiDisclosures> {
		self.ai_modified.then(|| AiDisclosures {
			values: vec!["AI_MODIFIED"],
		})
	}

	/// Make a pin of a picture on the web, once for each `token`
	/// ([Create Pin](https://developers.pinterest.com/docs/api/v5/pins-create/)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came.
	pub async fn create_pin(
		&self,
		receipts: &CallReceipts,
		pin: PinterestNewPin,
		token: CallToken,
	) -> Result<PinterestPin> {
		let client = self.clone();
		let new = self.new_pin(pin.clone())?;
		CallReceipts::once(
			Some(receipts),
			"pinterest/create-pin",
			token,
			pin,
			move |_| {
				Box::pin(async move {
					client.post(&new).await.map(PinterestPin::from)
				})
			},
			|made| vec![made.id.clone()],
			self.read_again(),
		)
		.await
	}

	/// `pin` as Pinterest is sent it.
	fn new_pin(&self, pin: PinterestNewPin) -> Result<NewPin> {
		let said = |text: String| Some(text).filter(|text| !text.is_empty());
		let link = pin.link.map(|link| link.to_string());
		if pin.alt_text.trim().is_empty() {
			bevybail!("the picture has no alt text");
		}
		for (field, text, most) in [
			("title", &pin.title, Self::LONGEST_TITLE),
			("description", &pin.description, Self::LONGEST_DESCRIPTION),
			("alt text", &pin.alt_text, Self::LONGEST_ALT),
			(
				"link",
				link.as_ref().unwrap_or(&String::new()),
				Self::LONGEST_LINK,
			),
		] {
			Self::check_length(field, text, most)?;
		}
		NewPin {
			board_id: pin.board,
			board_section_id: pin.section,
			title: said(pin.title),
			description: said(pin.description),
			alt_text: said(pin.alt_text),
			link,
			ai_disclosures: self.disclosures(),
			media_source: MediaSource::ImageUrl {
				url: pin.image.to_string(),
			},
		}
		.xok()
	}

	/// Save a public pin to `board`, once for each `token`
	/// ([Save Pin](https://developers.pinterest.com/docs/api/v5/pins-save/)).
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::OutcomeUnknown`] where no reply came.
	pub fn save_pin(
		&self,
		receipts: &CallReceipts,
		pin: SmolStr,
		board: SmolStr,
		section: Option<SmolStr>,
		token: CallToken,
	) -> Reply<PinterestPin> {
		let client = self.clone();
		let arguments = (pin.clone(), board.clone(), section.clone());
		CallReceipts::once(
			Some(receipts),
			"pinterest/save-pin",
			token,
			arguments,
			move |_| {
				Box::pin(async move {
					let mut body = json!({ "board_id": board });
					if let Some(section) = section {
						body["board_section_id"] = section.as_str().into();
					}
					client
						.create::<WirePin>(
							"save pin",
							Self::pin_path(&pin).push("save"),
							&body,
							Self::LOOK,
						)
						.await
						.map(PinterestPin::from)
				})
			},
			|made| vec![made.id.clone()],
			self.read_again(),
		)
	}

	/// Reads the pin a receipt names.
	fn read_again(
		&self,
	) -> impl 'static + Send + FnOnce(Vec<SmolStr>) -> Reply<PinterestPin> {
		let client = self.clone();
		move |made| {
			Box::pin(async move {
				let [id] = made.as_slice() else {
					bevybail!("its receipt names no pin");
				};
				client
					.pin(id)
					.await?
					.ok_or_else(|| bevyhow!("the pin made is there no more"))
			})
		}
	}

	/// Remove a pin
	/// ([Delete Pin](https://developers.pinterest.com/docs/api/v5/pins-delete/)).
	pub(crate) async fn remove_pin(&self, pin: &str) -> Result {
		let request = Request::new(HttpMethod::Delete, Self::pin_path(pin));
		self.writes
			.send("remove pin", request, Resend::Safe)
			.await
			.map(drop)
	}

	/// What was counted of a pin over `days` up to today
	/// ([Get Pin analytics](https://developers.pinterest.com/docs/api/v5/pins-analytics/)).
	pub async fn counted(
		&self,
		pin: &str,
		days: u32,
	) -> Result<PinterestCounted> {
		if !(1..=Self::MOST_DAYS).contains(&days) {
			bevybail!("a pin is counted over 1 to {} days", Self::MOST_DAYS);
		}
		let last_day = Date::today();
		let first_day = last_day.add_days(1 - i64::from(days));
		let path = Self::pin_path(pin)
			.push("analytics")
			.with_param("start_date", first_day.to_string())
			.with_param("end_date", last_day.to_string())
			.with_param("metric_types", Self::METRICS);
		let split = self
			.analytics
			.send("count pin", Request::get(path), Resend::Safe)
			.await?
			.json::<BTreeMap<SmolStr, WireMetrics>>()?;
		// asked of every kind of device together, they come under one name
		let mut metrics = split.into_values();
		let (Some(all), None) = (metrics.next(), metrics.next()) else {
			bevybail!("Pinterest counted a pin in other than one part");
		};
		let known = |metrics: Option<BTreeMap<SmolStr, Option<f64>>>| {
			metrics
				.unwrap_or_default()
				.into_iter()
				.filter_map(|(name, count)| (name, count?).xsome())
				.collect::<BTreeMap<_, _>>()
		};
		PinterestCounted {
			first_day,
			last_day,
			period: known(all.summary_metrics),
			lifetime: known(all.lifetime_metrics),
		}
		.xok()
	}

	/// The pin a call would make, for whoever is asked to consent to it.
	pub(crate) async fn describe_pin(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let image = Verb::argument(&cx.input, "image")?;
		let mut line = format!(
			"the picture at `{image}` on {}",
			Self::described_board(&cx).await?
		);
		for field in ["title", "description", "link"] {
			if let Some(said) = Verb::find_argument(&cx.input, field)? {
				line.push_str(&format!(", its {field} `{said}`"));
			}
		}
		line.xok()
	}

	/// The pin a call would save. Pinterest shows this app only the account's
	/// own, so it is told by its id.
	pub(crate) async fn describe_save(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let pin = Verb::argument(&cx.input, "pin")?;
		let board = Self::described_board(&cx).await?;
		format!("the pin `{pin}` to {board}").xok()
	}
}
