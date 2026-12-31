//! WhatsApp's messages, by the
//! [webhook reference](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/reference/messages).
use super::markup::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Who a message is for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(super) struct WhatsAppRecipient {
	pub recipient_type: &'static str,
	/// A phone number, or a group's id.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub to: Option<SmolStr>,
	/// The id somebody has for the business.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub recipient: Option<SmolStr>,
}

/// One delivery, several accounts' at once.
#[derive(Deserialize)]
pub(super) struct WhatsAppDelivery {
	pub object: SmolStr,
	#[serde(default)]
	pub entry: Vec<WhatsAppEntry>,
}

#[derive(Deserialize)]
pub(super) struct WhatsAppEntry {
	#[serde(default)]
	pub changes: Vec<WhatsAppChange>,
}

/// `value` is of the shape `field` has it.
#[derive(Deserialize)]
pub(super) struct WhatsAppChange {
	pub field: SmolStr,
	pub value: serde_json::Value,
}

/// What a `messages` webhook tells of one number.
#[derive(Deserialize)]
pub(super) struct WhatsAppValue {
	pub metadata: WhatsAppMetadata,
	#[serde(default)]
	contacts: Vec<WhatsAppContact>,
	/// Each a [`WhatsAppMessage`], read one by one.
	#[serde(default)]
	pub messages: Vec<serde_json::Value>,
	#[serde(default)]
	statuses: Vec<WhatsAppStatus>,
	#[serde(default)]
	errors: Vec<WhatsAppError>,
}

#[derive(Deserialize)]
pub(super) struct WhatsAppMetadata {
	#[serde(default)]
	display_phone_number: SmolStr,
	pub phone_number_id: SmolStr,
}

#[derive(Deserialize)]
struct WhatsAppContact {
	#[serde(default)]
	profile: WhatsAppProfile,
	wa_id: Option<SmolStr>,
	user_id: Option<SmolStr>,
}

#[derive(Default, Deserialize)]
struct WhatsAppProfile {
	#[serde(default)]
	name: SmolStr,
}

/// What became of a message sent.
#[derive(Deserialize)]
struct WhatsAppStatus {
	id: SmolStr,
	status: SmolStr,
	#[serde(default)]
	errors: Vec<WhatsAppError>,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppError {
	code: i64,
	#[serde(default)]
	title: String,
	error_data: Option<WhatsAppErrorData>,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppErrorData {
	details: Option<String>,
}

impl WhatsAppError {
	fn describe(&self) -> String {
		let details = self
			.error_data
			.as_ref()
			.and_then(|data| data.details.as_deref())
			.filter(|details| !details.is_empty());
		format!("{} ({})", details.unwrap_or(&self.title), self.code)
	}
}

impl WhatsAppValue {
	/// Say which messages were not delivered, WhatsApp having accepted each of
	/// them, and nothing else hearing of it.
	pub fn report_failures(&self) {
		for status in self
			.statuses
			.iter()
			.filter(|status| status.status == "failed")
		{
			let why = status
				.errors
				.iter()
				.map(WhatsAppError::describe)
				.collect::<Vec<_>>()
				.join(", ");
			error!("WhatsApp did not deliver `{}`: {why}", status.id);
		}
		for err in &self.errors {
			error!("WhatsApp tells of an error: {}", err.describe());
		}
	}

	/// The name whoever sent `message` goes by, empty for none.
	pub fn name_of(&self, message: &WhatsAppMessage) -> &str {
		let is = |held: &Option<SmolStr>, sent: &Option<SmolStr>| {
			held.is_some() && held == sent
		};
		self.contacts
			.iter()
			.find(|contact| {
				is(&contact.user_id, &message.from_user_id)
					|| is(&contact.wa_id, &message.from)
			})
			.map(|contact| contact.profile.name.as_str())
			.unwrap_or_default()
	}

	/// Whether `message` is a reply to one of the number's own.
	pub fn answers(&self, message: &WhatsAppMessage) -> bool {
		message
			.context
			.as_ref()
			.and_then(|context| context.from.as_deref())
			.is_some_and(|from| {
				from.trim_start_matches('+')
					== self
						.metadata
						.display_phone_number
						.trim_start_matches('+')
			})
	}
}

/// One message, whose `kind` names the part it holds.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub(super) struct WhatsAppMessage {
	pub id: SmolStr,
	/// A phone number, left out for somebody who goes by a username.
	pub from: Option<SmolStr>,
	/// Whose id it is for this business alone.
	pub from_user_id: Option<SmolStr>,
	pub group_id: Option<SmolStr>,
	/// In seconds.
	pub timestamp: SmolStr,
	#[serde(rename = "type")]
	pub kind: SmolStr,
	pub context: Option<WhatsAppContext>,
	errors: Vec<WhatsAppError>,

	text: Option<WhatsAppText>,
	image: Option<WhatsAppMedia>,
	video: Option<WhatsAppMedia>,
	audio: Option<WhatsAppMedia>,
	document: Option<WhatsAppMedia>,
	sticker: Option<WhatsAppMedia>,
	location: Option<WhatsAppLocation>,
	contacts: Vec<WhatsAppCard>,
	button: Option<WhatsAppButton>,
	interactive: Option<WhatsAppInteractive>,
	order: Option<WhatsAppOrder>,
	edit: Option<WhatsAppEdit>,
	pub revoke: Option<WhatsAppRevoke>,
}

/// What a message answers, or that it was forwarded.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct WhatsAppContext {
	from: Option<SmolStr>,
	id: Option<SmolStr>,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppText {
	body: String,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppMedia {
	id: SmolStr,
	mime_type: Option<SmolStr>,
	filename: Option<SmolStr>,
	caption: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppLocation {
	latitude: f64,
	longitude: f64,
	name: Option<String>,
	address: Option<String>,
}

/// Somebody's card, as a person shares it.
#[derive(Debug, Clone, Deserialize)]
struct WhatsAppCard {
	name: WhatsAppCardName,
	#[serde(default)]
	phones: Vec<WhatsAppCardPhone>,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppCardName {
	formatted_name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppCardPhone {
	phone: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppButton {
	text: String,
}

/// What was chosen of what a business offered.
#[derive(Debug, Clone, Deserialize)]
struct WhatsAppInteractive {
	list_reply: Option<WhatsAppChoice>,
	button_reply: Option<WhatsAppChoice>,
	product: Option<WhatsAppChoice>,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppChoice {
	title: String,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppOrder {
	text: Option<String>,
	#[serde(default)]
	product_items: Vec<WhatsAppOrderItem>,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppOrderItem {
	product_retailer_id: SmolStr,
	quantity: serde_json::Number,
	item_price: serde_json::Number,
	currency: SmolStr,
}

#[derive(Debug, Clone, Deserialize)]
struct WhatsAppEdit {
	original_message_id: SmolStr,
	/// Without an id or a time of its own.
	message: Box<WhatsAppMessage>,
}

#[derive(Debug, Clone, Deserialize)]
pub(super) struct WhatsAppRevoke {
	pub original_message_id: SmolStr,
}

impl WhatsAppMessage {
	/// Who sent it, by the id they have for this business, else their phone
	/// number.
	pub fn person(&self) -> Result<&str> {
		self.from_user_id
			.as_deref()
			.or(self.from.as_deref())
			.filter(|person| !person.is_empty())
			.ok_or_else(|| bevyhow!("a message names nobody who sent it"))
	}

	/// The part its kind names.
	pub fn part<'a, T>(&self, part: &'a Option<T>) -> Result<&'a T> {
		part.as_ref().ok_or_else(|| {
			bevyhow!("a message is of `{}` and has none", self.kind)
		})
	}

	/// The message this edits as it now stands, under the id it had.
	pub fn edited(&self) -> Result<Self> {
		let edit = self.part(&self.edit)?;
		Self {
			id: edit.original_message_id.clone(),
			timestamp: self.timestamp.clone(),
			..*edit.message.clone()
		}
		.xok()
	}

	/// What it says, `None` where that is nothing: a reaction, or a notice that
	/// somebody's number changed.
	pub fn post(&self, author: ThreadActor) -> Result<Option<VendorPost>> {
		if matches!(self.kind.as_str(), "reaction" | "system") {
			return None.xok();
		}
		let media = self.media()?;
		VendorPost {
			id: VendorPostId::parse(&self.id)?,
			author,
			text: self.words(media)?,
			files: media
				.map(|media| VendorFile {
					reference: media.id.clone(),
					name: media.filename.clone(),
					media_type: media
						.mime_type
						.as_deref()
						.map(MediaType::from_content_type),
					size: None,
				})
				.into_iter()
				.collect(),
			sent: Timestamp::from_secs(self.timestamp.parse::<i64>()?),
			reply_to: self
				.context
				.as_ref()
				.and_then(|context| context.id.as_deref())
				.map(VendorPostId::parse)
				.transpose()?,
			thread: None,
		}
		.xsome()
		.xok()
	}

	/// The file it holds. One WhatsApp could not pass on has errors and none.
	fn media(&self) -> Result<Option<&WhatsAppMedia>> {
		let part = match self.kind.as_str() {
			"image" => &self.image,
			"video" => &self.video,
			"audio" => &self.audio,
			"document" => &self.document,
			"sticker" => &self.sticker,
			_ => return None.xok(),
		};
		match self.errors.is_empty() {
			true => self.part(part)?.xsome().xok(),
			false => part.as_ref().xok(),
		}
	}

	/// Its words, a kind without any put into them.
	fn words(&self, media: Option<&WhatsAppMedia>) -> Result<String> {
		if let Some(err) = self.errors.first() {
			return format!(
				"[a message WhatsApp did not pass on: {}]",
				err.describe()
			)
			.xok();
		}
		if let Some(media) = media {
			return media
				.caption
				.as_deref()
				.map(WhatsAppMarkup::read)
				.unwrap_or_default()
				.xok();
		}
		match self.kind.as_str() {
			"text" => WhatsAppMarkup::read(&self.part(&self.text)?.body),
			"button" => self.part(&self.button)?.text.clone(),
			"interactive" => self.part(&self.interactive)?.words(),
			"location" => self.part(&self.location)?.words(),
			"order" => self.part(&self.order)?.words(),
			"contacts" => self
				.contacts
				.iter()
				.map(WhatsAppCard::words)
				.collect::<Vec<_>>()
				.join("\n"),
			kind => format!("[a message of a kind not read here: {kind}]"),
		}
		.xok()
	}
}

impl WhatsAppInteractive {
	fn words(&self) -> String {
		self.list_reply
			.as_ref()
			.or(self.button_reply.as_ref())
			.or(self.product.as_ref())
			.map(|choice| choice.title.clone())
			.unwrap_or_else(|| "[a choice of a kind not read here]".into())
	}
}

impl WhatsAppLocation {
	/// `Location: Philz Coffee, 101 Forest Ave (37.4421, -122.1615)`.
	fn words(&self) -> String {
		let place = [&self.name, &self.address]
			.into_iter()
			.flatten()
			.filter(|part| !part.is_empty())
			.cloned()
			.collect::<Vec<_>>()
			.join(", ");
		let point = format!("{}, {}", self.latitude, self.longitude);
		match place.is_empty() {
			true => format!("Location: {point}"),
			false => format!("Location: {place} ({point})"),
		}
	}
}

impl WhatsAppCard {
	/// `Contact: Barbara J. Johnson, +1 (650) 555-6666`.
	fn words(&self) -> String {
		let phones = self.phones.iter().filter_map(|held| held.phone.clone());
		core::iter::once(self.name.formatted_name.clone())
			.chain(phones)
			.collect::<Vec<_>>()
			.join(", ")
			.xmap(|card| format!("Contact: {card}"))
	}
}

impl WhatsAppOrder {
	/// `Order: 2 of di9ozbzfi4 at 30 USD`, beneath what was written with it.
	fn words(&self) -> String {
		let items = self
			.product_items
			.iter()
			.map(|item| {
				format!(
					"{} of {} at {} {}",
					item.quantity,
					item.product_retailer_id,
					item.item_price,
					item.currency
				)
			})
			.collect::<Vec<_>>()
			.join(", ");
		self.text
			.clone()
			.filter(|text| !text.is_empty())
			.into_iter()
			.chain([format!("Order: {items}")])
			.collect::<Vec<_>>()
			.join("\n\n")
	}
}
