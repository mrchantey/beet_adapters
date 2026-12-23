//! [`InboxThreads`], the conversations of an inbox as [`VendorThreads`].
use super::link::*;
use super::platform::*;
use super::types::*;
use crate::files::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// What people wrote, and the answers they had.
#[derive(Clone)]
pub(crate) struct InboxThreads {
	pub inbox: MetaInbox,
	pub files: MetaFiles,
}

/// One message to be made, Meta holding words and files apart.
#[derive(Debug, PartialEq)]
enum InboxSend {
	Text(String),
	File { name: String, media: MediaBytes },
}

impl InboxPlatform {
	/// `posts` as the messages they are, the words first. Meta documents no
	/// markup, so they go plain.
	fn messages(&self, posts: Vec<IntoPost>) -> Result<Vec<InboxSend>> {
		let mut words = Vec::new();
		let mut files = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => {
					words.push(PostMarkup::parse(&text).to_plain())
				}
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes { bytes, .. } if bytes.is_empty() => {
					bevybail!("{} takes no empty file", self.name)
				}
				IntoPost::Bytes { bytes, .. }
					if let Some(limit) = self.largest_file
						&& bytes.len() > limit =>
				{
					return Err(VendorThreadError::FileTooLarge {
						limit,
						found: bytes.len(),
					}
					.into());
				}
				IntoPost::Bytes {
					media_type,
					bytes,
					file_stem,
				} => files.push(InboxSend::File {
					name: Self::file_name(&media_type, file_stem.as_deref()),
					media: MediaBytes::new(media_type, bytes),
				}),
				_ => bevybail!("{} is sent no such post", self.name),
			}
		}
		let text = words.join("\n\n");
		if let Some(found) = self.text_limit.exceeded_by(&text) {
			return Err(VendorThreadError::TooLong {
				limit: self.text_limit,
				found,
			}
			.into());
		}
		if !text.trim().is_empty() {
			files.insert(0, InboxSend::Text(text));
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
		&self,
		person: &str,
		message: InboxSend,
		reply_to: Option<&VendorPostId>,
	) -> Result<Request> {
		const PATH: &str = "me/messages";
		let recipient = json!({ "id": person });
		let reply_to = reply_to.map(|post| json!({ "mid": post.as_str() }));
		match message {
			InboxSend::Text(text) => {
				let mut body = json!({
					"recipient": recipient,
					"message": { "text": text },
				});
				if let Some(kind) = self.messaging_type {
					body["messaging_type"] = kind.into();
				}
				if let Some(reply_to) = reply_to {
					body["reply_to"] = reply_to;
				}
				Request::post(PATH).with_json_body(&body)
			}
			InboxSend::File { name, media } => {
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
					.with_part(MultipartPart::field(
						"message",
						message.to_string(),
					));
				if let Some(kind) = self.messaging_type {
					form.push(MultipartPart::field("messaging_type", kind));
				}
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
}

impl InboxThreads {
	/// Where what became of a send would show.
	const LOOK: &'static str = "look in the conversation";

	async fn say(&self, request: Request) -> Result<VendorPostId> {
		#[derive(Deserialize)]
		struct Answer {
			message_id: SmolStr,
		}
		let answer = self
			.inbox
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
		let person = MetaInbox::person_of(&thread)?;
		let request = Request::post("me/messages").with_json_body(&json!({
			"recipient": { "id": person },
			"sender_action": action,
		}))?;
		self.inbox
			.graph()
			.send(action, request, Resend::Safe)
			.await
			.map_err(Self::explain)?;
		OK
	}
}

impl ProductProvider for InboxThreads {
	fn id(&self) -> &'static str { self.inbox.platform().product }
	fn describe(&self) -> String { self.inbox.describe() }
}

impl VendorThreadProvider for InboxThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::OlderHistory => Some(
				"only the last 20 messages of a conversation are told of, an \
				 older one answering that it was deleted",
			),
			VendorThreadAbility::Open => {
				Some("a person writes first, and no call begins a conversation")
			}
			VendorThreadAbility::SendFiles
				if self.inbox.platform().largest_file.is_none() =>
			{
				Some(
					"a file is sent by a public address alone, and what a \
					 post holds has none",
				)
			}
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

	fn text_limit(&self) -> TextLimit { self.inbox.platform().text_limit }

	fn me(&self) -> Reply<Actor> {
		let inbox = self.inbox.clone();
		Box::pin(async move { inbox.actor(&inbox.owner().await?).await })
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
			let person = MetaInbox::person_of(&thread)?;
			let mut sent = Vec::new();
			let platform = this.inbox.platform();
			for message in platform.messages(posts)? {
				// the first of them answers, and the rest follow it
				let reply_to = reply_to.as_ref().filter(|_| sent.is_empty());
				let request = platform.request(&person, message, reply_to)?;
				match this.say(request).await {
					Ok(id) => sent.push(id),
					Err(err) if sent.is_empty() => return Err(err),
					Err(err) => {
						warn!(
							"a part of a send to {} failed: {err}",
							platform.name
						);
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
			let (message, id) = InboxFileRef::read(&file.reference)?;
			let held = this
				.inbox
				.attachments(message)
				.await?
				.into_iter()
				.find(|held| held.id == id)
				.ok_or_else(|| {
					bevyhow!("its message no longer holds the file")
				})?;
			let url = held
				.url()
				.ok_or_else(|| bevyhow!("Meta names no file to read"))?;
			this.files.read(url).await
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let inbox = self.inbox.clone();
		Box::pin(async move {
			let held = inbox.conversations(page).await?;
			let mut items = Vec::with_capacity(held.items.len());
			for mut conversation in held.items {
				items.extend(inbox.thread(&mut conversation).await?);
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
		let inbox = self.inbox.clone();
		Box::pin(async move {
			let person = MetaInbox::person_of(&thread)?;
			let held = inbox
				.conversation_with(
					&person,
					&Conversation::fields_with_messages(),
				)
				.await?;
			let messages = match held.messages {
				Some(messages) => messages.paged(Ok)?.items,
				None => Vec::new(),
			};
			Paged::whole(inbox.posts(messages).await?).xok()
		})
	}

	fn actors(
		&self,
		thread: VendorThreadId,
		_: Option<PageCursor>,
	) -> Reply<Paged<Actor>> {
		let inbox = self.inbox.clone();
		Box::pin(async move {
			let person = MetaInbox::person_of(&thread)?;
			let mut held = inbox
				.conversation_with(&person, Conversation::FIELDS)
				.await?;
			let mut actors = Vec::new();
			for person in MetaInbox::people(&mut held)? {
				actors.push(inbox.actor(&person).await?);
			}
			Paged::whole(actors).xok()
		})
	}

	/// A whole conversation is marked, whatever came after `post` with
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

	const LARGEST_FILE: usize = 25;
	const PLATFORM: InboxPlatform = InboxPlatform {
		product: "messenger",
		name: "Messenger",
		owner_fields: "id,name",
		text_limit: TextLimit {
			chars: 100,
			..TextLimit::UNLIMITED
		},
		largest_file: Some(LARGEST_FILE),
		messaging_type: None,
		interval: Duration::ZERO,
	};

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
		let sends = PLATFORM
			.messages(vec![
				file("a\"b", 3),
				"**look** at [this](https://example.com/a)".into(),
			])
			.unwrap();
		sends[0].xpect_eq(InboxSend::Text(
			"look at this (https://example.com/a)".into(),
		));
		let InboxSend::File { name, .. } = &sends[1] else {
			panic!("the file is a message of its own");
		};
		name.as_str().xpect_eq("a_b.png");
	}

	#[beet::test]
	fn refuses_what_is_too_large() {
		let err = PLATFORM
			.messages(vec!["hello".into(), file("cat", LARGEST_FILE + 1)])
			.unwrap_err();
		matches!(
			err.downcast_ref::<VendorThreadError>(),
			Some(VendorThreadError::FileTooLarge { .. })
		)
		.xpect_true();
	}
}
