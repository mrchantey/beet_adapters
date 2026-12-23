//! [`WhatsAppThreads`], a number's conversations as [`VendorThreads`].
use super::markup::*;
use super::number::*;
use super::types::*;
use crate::files::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// What people wrote, and the answers they had.
#[derive(Clone)]
pub(super) struct WhatsAppThreads(pub WhatsAppNumber);

/// One message to be made.
#[derive(Debug, PartialEq)]
enum WhatsAppSend {
	Text(String),
	File {
		kind: WhatsAppFileKind,
		name: String,
		media: MediaBytes,
		caption: Option<String>,
	},
}

/// The kinds of file a message holds, by
/// [Supported media types](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/media#supported-media-types).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WhatsAppFileKind {
	Image,
	Video,
	Audio,
	Document,
}

impl WhatsAppFileKind {
	const MEGABYTE: usize = 1024 * 1024;
	/// The largest file of any kind.
	const LARGEST: usize = 100 * Self::MEGABYTE;

	/// What `media` is shown as, one too large for its own kind being a
	/// document.
	fn of(media: &MediaBytes) -> Self {
		let (kind, megabytes) = match media.media_type() {
			MediaType::Jpeg | MediaType::Png | MediaType::Webp => {
				(Self::Image, 5)
			}
			MediaType::Mp4 => (Self::Video, 16),
			MediaType::Mp3 | MediaType::Aac | MediaType::Ogg => {
				(Self::Audio, 16)
			}
			_ => return Self::Document,
		};
		match media.bytes().len() > megabytes * Self::MEGABYTE {
			true => Self::Document,
			false => kind,
		}
	}

	fn name(&self) -> &'static str {
		match self {
			Self::Image => "image",
			Self::Video => "video",
			Self::Audio => "audio",
			Self::Document => "document",
		}
	}
}

impl WhatsAppSend {
	/// "Maximum 4096 characters"
	/// ([Text messages](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/text-messages)).
	const TEXT: TextLimit = TextLimit {
		chars: 4_096,
		..TextLimit::UNLIMITED
	};
	/// "Maximum 1024 characters"
	/// ([Image messages](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/image-messages)).
	const CAPTION: TextLimit = TextLimit {
		chars: 1_024,
		..TextLimit::UNLIMITED
	};

	/// `posts` as the messages they are, the words with the first file where it
	/// may hold them, else before it.
	fn all(posts: Vec<IntoPost>) -> Result<Vec<Self>> {
		let mut words = Vec::new();
		let mut messages = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => {
					words.push(WhatsAppMarkup::write(&text))
				}
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes {
					media_type,
					bytes,
					file_stem,
				} => messages.push(Self::file(
					media_type,
					bytes,
					file_stem.as_deref(),
				)?),
				_ => bevybail!("WhatsApp is sent no such post"),
			}
		}
		let text = words.join("\n\n");
		if let Some(found) = Self::TEXT.exceeded_by(&text) {
			return Err(VendorThreadError::TooLong {
				limit: Self::TEXT,
				found,
			}
			.into());
		}
		if text.trim().is_empty() {
			return match messages.is_empty() {
				true => bevybail!("there is nothing to send"),
				false => messages.xok(),
			};
		}
		match messages.first_mut() {
			Some(Self::File { kind, caption, .. })
				if *kind != WhatsAppFileKind::Audio
					&& Self::CAPTION.exceeded_by(&text).is_none() =>
			{
				*caption = Some(text)
			}
			_ => messages.insert(0, Self::Text(text)),
		}
		messages.xok()
	}

	fn file(
		media_type: MediaType,
		bytes: Vec<u8>,
		stem: Option<&str>,
	) -> Result<Self> {
		if bytes.is_empty() {
			bevybail!("WhatsApp takes no empty file");
		}
		if bytes.len() > WhatsAppFileKind::LARGEST {
			return Err(VendorThreadError::FileTooLarge {
				limit: WhatsAppFileKind::LARGEST,
				found: bytes.len(),
			}
			.into());
		}
		let name = MetaFiles::name(&media_type, stem);
		// plain is the one text it lists, the name still saying which it is
		let media_type = match media_type.is_text() {
			true => MediaType::Text,
			false => media_type,
		};
		let media = MediaBytes::new(media_type, bytes);
		Self::File {
			kind: WhatsAppFileKind::of(&media),
			name,
			media,
			caption: None,
		}
		.xok()
	}
}

impl WhatsAppThreads {
	/// There is nowhere to look but where it would have arrived.
	const LOOK: &'static str =
		"only the person it was sent to can see whether it came";

	/// Everything a `messages` call holds, `body` beside who asks.
	async fn act(
		&self,
		action: &'static str,
		mut body: serde_json::Value,
		resend: Resend,
	) -> Result<ApiResponse> {
		body["messaging_product"] = "whatsapp".into();
		let request =
			Request::post(self.0.path("messages")).with_json_body(&body)?;
		self.0
			.graph
			.send(action, request, resend)
			.await
			.map_err(Self::explain)
	}

	/// The time to answer having run out as the contract says it, any other
	/// error as it is.
	fn explain(err: BevyError) -> BevyError {
		match err.downcast_ref::<ApiError>() {
			Some(ApiError { failure, .. })
				if MetaReader::is_past_window(&failure.code) =>
			{
				VendorThreadError::ReplyPeriodOver.into()
			}
			_ => err,
		}
	}

	/// Make one message
	/// ([Send messages](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/send-messages)).
	async fn say(
		&self,
		recipient: &WhatsAppRecipient,
		message: WhatsAppSend,
		reply_to: Option<&VendorPostId>,
	) -> Result<VendorPostId> {
		#[derive(Deserialize)]
		struct Answer {
			messages: Vec<Sent>,
		}
		#[derive(Deserialize)]
		struct Sent {
			id: SmolStr,
		}
		let mut body = serde_json::to_value(recipient)?;
		if let Some(post) = reply_to {
			body["context"] = json!({ "message_id": post.as_str() });
		}
		match message {
			WhatsAppSend::Text(text) => {
				body["type"] = "text".into();
				body["text"] = json!({ "body": text });
			}
			WhatsAppSend::File {
				kind,
				name,
				media,
				caption,
			} => {
				let mut file =
					json!({ "id": self.upload(&name, media).await? });
				if let Some(caption) = caption {
					file["caption"] = caption.into();
				}
				if kind == WhatsAppFileKind::Document {
					file["filename"] = name.into();
				}
				body["type"] = kind.name().into();
				body[kind.name()] = file;
			}
		}
		let resend = Resend::Once { look: Self::LOOK };
		let answer = self
			.act("send message", body, resend)
			.await?
			.json::<Answer>()?;
		match answer.messages.first() {
			Some(sent) => VendorPostId::parse(&sent.id),
			None => bevybail!("WhatsApp named no message it made"),
		}
	}

	/// Give WhatsApp a file, answering its id
	/// ([Upload media](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/media#upload-media)).
	async fn upload(&self, name: &str, media: MediaBytes) -> Result<SmolStr> {
		#[derive(Deserialize)]
		struct Answer {
			id: SmolStr,
		}
		let form = Multipart::default()
			.with_part(MultipartPart::field("messaging_product", "whatsapp"))
			.with_part(MultipartPart::field(
				"type",
				media.media_type().to_string(),
			))
			.with_part(
				MultipartPart::new(media)
					.with_name("file")
					.with_filename(name),
			);
		let (content_type, body) = form.encode_form();
		let request = Request::post(self.0.path("media"))
			.with_header_raw("content-type", &content_type)
			.with_body(body);
		// one uploaded twice is in no message, and goes after 30 days
		self.0
			.graph
			.send("upload file", request, Resend::Safe)
			.await?
			.json::<Answer>()?
			.id
			.xok()
	}

	/// Where WhatsApp keeps a file, for five minutes
	/// ([Get media URL](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/media#get-media-url)).
	async fn address(&self, file: &str) -> Result<Url> {
		#[derive(Deserialize)]
		struct Answer {
			url: Url,
		}
		let request =
			Request::get(file).with_param("phone_number_id", &self.0.id);
		self.0
			.graph
			.send("get file address", request, Resend::Safe)
			.await?
			.json::<Answer>()?
			.url
			.xok()
	}

	/// Mark `post` read, and show typing beside it where that is asked
	/// ([Typing indicators](https://developers.facebook.com/documentation/business-messaging/whatsapp/typing-indicators)).
	async fn see(&self, post: &VendorPostId, is_typing: bool) -> Result {
		let mut body = json!({
			"status": "read",
			"message_id": post.as_str(),
		});
		if is_typing {
			body["typing_indicator"] = json!({ "type": "text" });
		}
		self.act("mark read", body, Resend::Safe).await?;
		OK
	}
}

impl ProductProvider for WhatsAppThreads {
	fn id(&self) -> &'static str { WhatsApp::ID }
	fn describe(&self) -> String { self.0.describe() }
}

impl VendorThreadProvider for WhatsAppThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::List => {
				Some("no call lists the people who have written to a number")
			}
			VendorThreadAbility::History
			| VendorThreadAbility::OlderHistory => Some(
				"no call reads back a message, which its webhook tells of once",
			),
			VendorThreadAbility::Actors => {
				Some("a person is named only beside what they write")
			}
			VendorThreadAbility::Open => Some(
				"a person writes first, or is sent a template Meta approved, \
				 which this does not send",
			),
			VendorThreadAbility::Revise => {
				Some("no call edits a message or takes one back")
			}
			VendorThreadAbility::TellsRevisions => Some(
				"an edit or a deletion is told of only for a number the \
				 WhatsApp Business app uses too, where it is landed",
			),
			VendorThreadAbility::Keyed => {
				Some("the Messages API documents no key that has one made once")
			}
			VendorThreadAbility::ReplyTo
			| VendorThreadAbility::SendFiles
			| VendorThreadAbility::MarkRead
			| VendorThreadAbility::ShowTyping => None,
		}
	}

	fn text_limit(&self) -> TextLimit { WhatsAppSend::TEXT }

	fn me(&self) -> Reply<Actor> {
		let number = self.0.clone();
		Box::pin(async move { number.me().await })
	}

	fn send(
		&self,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		reply_to: Option<VendorPostId>,
		_: CallToken,
	) -> Reply<Vec<VendorPostId>> {
		let this = self.clone();
		Box::pin(async move {
			let recipient = WhatsAppNumber::recipient(&thread)?;
			let mut sent = Vec::new();
			for message in WhatsAppSend::all(posts)? {
				// the first of them answers, and the rest follow it
				let reply_to = reply_to.as_ref().filter(|_| sent.is_empty());
				match this.say(&recipient, message, reply_to).await {
					Ok(id) => sent.push(id),
					Err(err) if sent.is_empty() => return Err(err),
					Err(err) => {
						warn!("a part of a send to WhatsApp failed: {err}");
						return Err(
							VendorThreadError::PartlySent { sent }.into()
						);
					}
				}
			}
			sent.xok()
		})
	}

	fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move {
			let url = this.address(&file.reference).await?;
			this.0.files.read(&url).await
		})
	}

	fn mark_read(&self, _: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.see(&post, false).await })
	}

	/// Against the last message heard, which is marked read by it.
	fn show_typing(&self, thread: VendorThreadId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let post = this.0.last_heard(&thread).ok_or_else(|| {
				bevyhow!(
					"WhatsApp shows typing beside a message, and none has come \
					 in `{thread}` since this began"
				)
			})?;
			this.see(&post, true).await
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn file(media_type: MediaType, bytes: usize) -> IntoPost {
		IntoPost::Bytes {
			media_type,
			bytes: vec![1; bytes],
			file_stem: Some("map \"of\"\n beds".into()),
		}
	}

	/// The kind, name, type and caption of each message `posts` make.
	fn made(
		posts: Vec<IntoPost>,
	) -> Vec<(&'static str, String, MediaType, Option<String>)> {
		WhatsAppSend::all(posts)
			.unwrap()
			.into_iter()
			.map(|message| match message {
				WhatsAppSend::Text(text) => {
					("text", text, MediaType::Text, None)
				}
				WhatsAppSend::File {
					kind,
					name,
					media,
					caption,
				} => (kind.name(), name, media.media_type().clone(), caption),
			})
			.collect()
	}

	#[beet::test]
	fn words_go_with_the_first_file_that_takes_them() {
		let name = |extension: &str| format!("map _of__ beds.{extension}");
		made(vec![
			"**where**".into(),
			file(MediaType::Png, 1),
			file(MediaType::Csv, 1),
		])
		.xpect_eq(vec![
			("image", name("png"), MediaType::Png, Some("*where*".into())),
			("document", name("csv"), MediaType::Text, None),
		]);
		// a recording takes none, nor any file so many
		made(vec!["hear".into(), file(MediaType::Mp3, 1)]).xpect_eq(vec![
			("text", "hear".into(), MediaType::Text, None),
			("audio", name("mp3"), MediaType::Mp3, None),
		]);
		let long = "a".repeat(1_025);
		made(vec![long.as_str().into(), file(MediaType::Png, 1)])
			.len()
			.xpect_eq(2);
		// past what an image may be
		made(vec![file(
			MediaType::Png,
			5 * WhatsAppFileKind::MEGABYTE + 1,
		)])[0]
			.0
			.xpect_eq("document");
	}

	#[beet::test]
	fn refuses_what_is_too_much_or_nothing() {
		let refused = |posts| {
			WhatsAppSend::all(posts)
				.unwrap_err()
				.downcast_ref::<VendorThreadError>()
				.cloned()
		};
		matches!(
			refused(vec!["a".repeat(4_097).as_str().into()]),
			Some(VendorThreadError::TooLong { .. })
		)
		.xpect_true();
		matches!(
			refused(vec![file(
				MediaType::Bytes,
				WhatsAppFileKind::LARGEST + 1
			)]),
			Some(VendorThreadError::FileTooLarge { .. })
		)
		.xpect_true();
		refused(vec![file(MediaType::Png, 0)]).xpect_none();
		refused(vec!["  ".into()]).xpect_none();
	}

	#[beet::test]
	fn names_who_a_thread_is_with() {
		let recipient = |parts: &[&str]| {
			let thread = VendorThreadId::from_parts(parts).unwrap();
			WhatsAppNumber::recipient(&thread)
				.and_then(|held| serde_json::to_value(held)?.xok())
		};
		recipient(&["US.13491208655302741918"])
			.unwrap()
			.xpect_eq(json!({
				"recipient_type": "individual",
				"recipient": "US.13491208655302741918",
			}));
		recipient(&["16505551234"]).unwrap().xpect_eq(json!({
			"recipient_type": "individual", "to": "16505551234",
		}));
		recipient(&["group", "Y2FwaV9ncm91cDox="])
			.unwrap()
			.xpect_eq(json!({
				"recipient_type": "group", "to": "Y2FwaV9ncm91cDox=",
			}));
		recipient(&["somebody"]).xpect_err();
	}
}
