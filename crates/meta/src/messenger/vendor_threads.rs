//! [`MessengerThreads`], a Page's conversations as [`VendorThreads`].
use super::link::*;
use super::types::*;
use crate::files::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// What people wrote to a Page, and its answers.
#[derive(Clone)]
pub(super) struct MessengerThreads {
	pub link: MessengerLink,
	pub files: MetaFiles,
}

/// One message to be made, Messenger holding words and files apart.
#[derive(Debug, PartialEq)]
enum MessengerSend {
	Text(String),
	File { name: String, media: MediaBytes },
}

impl MessengerThreads {
	/// "Message text (UTF-8, max 2000 characters)"
	/// ([Send API](https://developers.facebook.com/documentation/business-messaging/messenger-platform/reference/messenger-platform-send-api)).
	const LONGEST: usize = 2_000;
	/// "up to 25 MB in size"
	/// ([Saving assets](https://developers.facebook.com/documentation/business-messaging/messenger-platform/send-messages/saving-assets#supported-asset-types)).
	const LARGEST_FILE: usize = 25 * 1024 * 1024;
	/// Where what became of a send would show.
	const LOOK: &'static str = "look in the conversation";

	fn limit() -> TextLimit {
		TextLimit {
			chars: Self::LONGEST,
			..default()
		}
	}

	/// `posts` as the messages they are, the words first. Messenger documents
	/// no markup, so they go plain.
	fn messages(posts: Vec<IntoPost>) -> Result<Vec<MessengerSend>> {
		let mut words = Vec::new();
		let mut files = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => {
					words.push(PostMarkup::parse(&text).to_plain())
				}
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes { bytes, .. } if bytes.is_empty() => {
					bevybail!("Messenger takes no empty file")
				}
				IntoPost::Bytes { bytes, .. }
					if bytes.len() > Self::LARGEST_FILE =>
				{
					return Err(VendorThreadError::FileTooLarge {
						limit: Self::LARGEST_FILE,
						found: bytes.len(),
					}
					.into());
				}
				IntoPost::Bytes {
					media_type,
					bytes,
					file_stem,
				} => files.push(MessengerSend::File {
					name: Self::file_name(&media_type, file_stem.as_deref()),
					media: MediaBytes::new(media_type, bytes),
				}),
				_ => bevybail!("Messenger is sent a text, a url or a file"),
			}
		}
		let text = words.join("\n\n");
		if let Some(found) = Self::limit().exceeded_by(&text) {
			return Err(VendorThreadError::TooLong {
				limit: Self::limit(),
				found,
			}
			.into());
		}
		if !text.trim().is_empty() {
			files.insert(0, MessengerSend::Text(text));
		}
		match files.is_empty() {
			true => bevybail!("there is nothing to send"),
			false => files.xok(),
		}
	}

	/// The name of a file, whatever would end it early in a form left out.
	fn file_name(media_type: &MediaType, stem: Option<&str>) -> String {
		let stem = stem
			.unwrap_or("file")
			.replace(|char: char| char.is_control() || char == '"', "_");
		match media_type.extension() {
			Some(extension) => format!("{stem}.{extension}"),
			None => stem,
		}
	}

	/// The request making one message
	/// ([Send a message](https://developers.facebook.com/documentation/business-messaging/messenger-platform/send-messages)).
	fn request(
		person: &str,
		message: MessengerSend,
		reply_to: Option<&VendorPostId>,
	) -> Result<Request> {
		const PATH: &str = "me/messages";
		// a person wrote first, or there is no thread
		const TYPE: &str = "RESPONSE";
		let recipient = json!({ "id": person });
		let reply_to = reply_to.map(|post| json!({ "mid": post.as_str() }));
		match message {
			MessengerSend::Text(text) => {
				let mut body = json!({
					"recipient": recipient,
					"messaging_type": TYPE,
					"message": { "text": text },
				});
				if let Some(reply_to) = reply_to {
					body["reply_to"] = reply_to;
				}
				Request::post(PATH).with_json_body(&body)
			}
			MessengerSend::File { name, media } => {
				let kind = match media.media_type() {
					media if media.is_image() => "image",
					media if media.is_video() => "video",
					media if media.is_audio() => "audio",
					_ => "file",
				};
				let message =
					json!({ "attachment": { "type": kind, "payload": {} } });
				let mut form = Multipart::default()
					.with_part(MultipartPart::field(
						"recipient",
						recipient.to_string(),
					))
					.with_part(MultipartPart::field("messaging_type", TYPE))
					.with_part(MultipartPart::field(
						"message",
						message.to_string(),
					));
				if let Some(reply_to) = reply_to {
					form.push(MultipartPart::field(
						"reply_to",
						reply_to.to_string(),
					));
				}
				form.push(
					MultipartPart::new(media)
						.with_name("filedata")
						.with_filename(name),
				);
				let (content_type, body) = form.encode_form();
				Request::post(PATH)
					.with_header_raw("content-type", &content_type)
					.with_body(body)
					.xok()
			}
		}
	}

	async fn say(&self, request: Request) -> Result<VendorPostId> {
		#[derive(Deserialize)]
		struct Answer {
			message_id: SmolStr,
		}
		let answer = self
			.link
			.graph()
			.send("send message", request, Resend::Once { look: Self::LOOK })
			.await
			.map_err(Self::explain)?
			.json::<Answer>()?;
		VendorPostId::parse(&answer.message_id)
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

	/// Show `action` in a thread
	/// ([Sender actions](https://developers.facebook.com/documentation/business-messaging/messenger-platform/send-messages/sender-actions)).
	async fn show(
		&self,
		thread: VendorThreadId,
		action: &'static str,
	) -> Result {
		let person = MessengerLink::person_of(&thread)?;
		let request = Request::post("me/messages").with_json_body(&json!({
			"recipient": { "id": person },
			"sender_action": action,
		}))?;
		self.link
			.graph()
			.send(action, request, Resend::Safe)
			.await
			.map_err(Self::explain)?;
		OK
	}
}

impl ProductProvider for MessengerThreads {
	fn id(&self) -> &'static str { Messenger::ID }
	fn describe(&self) -> String { self.link.describe() }
}

impl VendorThreadProvider for MessengerThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::OlderHistory => Some(
				"only the last 20 messages of a conversation are told of, an \
				 older one answering that it was deleted",
			),
			VendorThreadAbility::Open => Some(
				"a person writes to a Page first, which can begin no \
				 conversation",
			),
			VendorThreadAbility::Revise => {
				Some("no call edits a message or takes one back")
			}
			VendorThreadAbility::TellsRevisions => Some(
				"a conversation is read as it stands, saying of no message \
				 that it was edited or unsent",
			),
			VendorThreadAbility::Keyed => Some(
				"the Send API documents no key that has a message made once",
			),
			_ => None,
		}
	}

	fn text_limit(&self) -> TextLimit { Self::limit() }

	fn me(&self) -> Reply<Actor> {
		let link = self.link.clone();
		Box::pin(async move { link.actor(&link.page().await?).await })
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
			let person = MessengerLink::person_of(&thread)?;
			let mut sent = Vec::new();
			for message in Self::messages(posts)? {
				// the first of them answers, and the rest follow it
				let reply_to = reply_to.as_ref().filter(|_| sent.is_empty());
				let request = Self::request(&person, message, reply_to)?;
				match this.say(request).await {
					Ok(id) => sent.push(id),
					Err(err) if sent.is_empty() => return Err(err),
					Err(err) => {
						warn!("a part of a send to Messenger failed: {err}");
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
			let (message, id) = MessengerFileRef::read(&file.reference)?;
			let held = this
				.link
				.attachments(message)
				.await?
				.into_iter()
				.find(|held| held.id == id)
				.ok_or_else(|| {
					bevyhow!("its message no longer holds the file")
				})?;
			let url = held
				.url()
				.ok_or_else(|| bevyhow!("Messenger names no file to read"))?;
			this.files.read(url).await
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let link = self.link.clone();
		Box::pin(async move {
			let held = link.conversations(page).await?;
			let mut items = Vec::with_capacity(held.items.len());
			for mut conversation in held.items {
				items.extend(link.thread(&mut conversation).await?);
			}
			Paged {
				items,
				next: held.next,
			}
			.xok()
		})
	}

	fn history(
		&self,
		thread: VendorThreadId,
		_: Option<PageCursor>,
	) -> Reply<Paged<VendorPost>> {
		let link = self.link.clone();
		Box::pin(async move {
			let person = MessengerLink::person_of(&thread)?;
			let held = link
				.conversation_with(
					&person,
					&Conversation::fields_with_messages(),
				)
				.await?;
			let messages = match held.messages {
				Some(messages) => messages.paged(Ok)?.items,
				None => Vec::new(),
			};
			Paged::whole(link.posts(messages).await?).xok()
		})
	}

	fn actors(
		&self,
		thread: VendorThreadId,
		_: Option<PageCursor>,
	) -> Reply<Paged<Actor>> {
		let link = self.link.clone();
		Box::pin(async move {
			let person = MessengerLink::person_of(&thread)?;
			let mut held = link
				.conversation_with(&person, Conversation::FIELDS)
				.await?;
			let mut actors = Vec::new();
			for person in MessengerLink::people(&mut held)? {
				actors.push(link.actor(&person).await?);
			}
			Paged::whole(actors).xok()
		})
	}

	/// Messenger marks a whole conversation, whatever came after `post` with
	/// it.
	fn mark_read(&self, thread: VendorThreadId, _: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.show(thread, "mark_seen").await })
	}

	fn show_typing(&self, thread: VendorThreadId) -> Reply {
		let this = self.clone();
		Box::pin(async move { this.show(thread, "typing_on").await })
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn file(stem: &str, bytes: usize) -> IntoPost {
		IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: vec![1; bytes],
			file_stem: Some(stem.into()),
		}
	}

	/// The words go first and plain, then each file alone.
	#[beet::test]
	fn words_and_files_are_apart() {
		let sends = MessengerThreads::messages(vec![
			file("a\"b", 3),
			"**look** at [this](https://example.com/a)".into(),
		])
		.unwrap();
		sends[0].xpect_eq(MessengerSend::Text(
			"look at this (https://example.com/a)".into(),
		));
		let MessengerSend::File { name, .. } = &sends[1] else {
			panic!("the file is a message of its own");
		};
		name.as_str().xpect_eq("a_b.png");
	}

	#[beet::test]
	fn refuses_what_is_too_large() {
		let err = MessengerThreads::messages(vec![
			"hello".into(),
			file("cat", MessengerThreads::LARGEST_FILE + 1),
		])
		.unwrap_err();
		matches!(
			err.downcast_ref::<VendorThreadError>(),
			Some(VendorThreadError::FileTooLarge { .. })
		)
		.xpect_true();
	}
}
