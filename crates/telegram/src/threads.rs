//! [`TelegramThreads`], a bot's chats as [`VendorThreads`].
use crate::link::*;
use crate::markup::*;
use crate::prelude::*;
use crate::reader::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The chats one bot is written to in, and answers.
#[derive(Clone)]
pub(crate) struct TelegramThreads {
	pub link: TelegramLink,
	/// Where files are kept, beneath the bot's token too.
	pub files: ApiClient,
}

/// One message to be made.
#[derive(Debug, PartialEq)]
enum TelegramSend {
	Text(TelegramMarkup),
	File {
		kind: TelegramFileKind,
		name: String,
		media: MediaBytes,
		caption: Option<TelegramMarkup>,
	},
}

/// What a file is shown as, by
/// <https://core.telegram.org/bots/api#sending-files>.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TelegramFileKind {
	Photo,
	Animation,
	Document,
}

impl TelegramFileKind {
	const MEGABYTE: usize = 1024 * 1024;
	/// The largest file of any kind.
	const LARGEST: usize = 50 * Self::MEGABYTE;

	/// What `media` is shown as, a picture too large for one being a document.
	fn of(media: &MediaBytes) -> Self {
		match media.media_type() {
			MediaType::Jpeg | MediaType::Png | MediaType::Webp
				if media.bytes().len() <= 10 * Self::MEGABYTE =>
			{
				Self::Photo
			}
			MediaType::Gif => Self::Animation,
			_ => Self::Document,
		}
	}

	/// The method sending one, and the field of it holding the file.
	fn method(&self) -> (&'static str, &'static str) {
		match self {
			Self::Photo => ("sendPhoto", "photo"),
			Self::Animation => ("sendAnimation", "animation"),
			Self::Document => ("sendDocument", "document"),
		}
	}
}

impl TelegramSend {
	/// "1-4096 characters after entities parsing", from
	/// <https://core.telegram.org/bots/api#sendmessage>, counted in the units
	/// its entities are.
	const TEXT: TextLimit = TextLimit {
		utf16: 4_096,
		..TextLimit::UNLIMITED
	};
	/// "0-1024 characters after entities parsing", from
	/// <https://core.telegram.org/bots/api#sendphoto>.
	const CAPTION: TextLimit = TextLimit {
		utf16: 1_024,
		..TextLimit::UNLIMITED
	};

	/// `markdown` as Telegram takes it, refused where it is past `limit`.
	fn write(markdown: &str, limit: TextLimit) -> Result<TelegramMarkup> {
		let written = TelegramMarkup::write(markdown);
		match limit.exceeded_by(&written.text) {
			Some(found) => {
				Err(VendorThreadError::TooLong { limit, found }.into())
			}
			None => written.xok(),
		}
	}

	/// `posts` as the messages they are, the words with the first file where it
	/// may hold them, else before it.
	fn all(posts: Vec<IntoPost>) -> Result<Vec<Self>> {
		let mut words = Vec::new();
		let mut messages = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => words.push(text),
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes { bytes, .. } if bytes.is_empty() => {
					bevybail!("Telegram takes no empty file")
				}
				IntoPost::Bytes { bytes, .. }
					if bytes.len() > TelegramFileKind::LARGEST =>
				{
					return Err(VendorThreadError::FileTooLarge {
						limit: TelegramFileKind::LARGEST,
						found: bytes.len(),
					}
					.into());
				}
				IntoPost::Bytes {
					media_type,
					bytes,
					file_stem,
				} => {
					let name =
						VendorFile::name(&media_type, file_stem.as_deref());
					let media = MediaBytes::new(media_type, bytes);
					messages.push(Self::File {
						kind: TelegramFileKind::of(&media),
						name,
						media,
						caption: None,
					});
				}
				_ => bevybail!("Telegram is sent a text, a url or a file"),
			}
		}
		let text = Self::write(&words.join("\n\n"), Self::TEXT)?;
		if text.text.trim().is_empty() {
			return match messages.is_empty() {
				true => bevybail!("there is nothing to send"),
				false => messages.xok(),
			};
		}
		match messages.first_mut() {
			Some(Self::File { caption, .. })
				if Self::CAPTION.exceeded_by(&text.text).is_none() =>
			{
				*caption = Some(text)
			}
			_ => messages.insert(0, Self::Text(text)),
		}
		messages.xok()
	}
}

impl TelegramThreads {
	/// Where what became of a send would show.
	const LOOK: &'static str = "look in the chat";

	/// <https://core.telegram.org/bots/api#file>
	pub fn files_base() -> Result<Url> {
		Url::parse("https://api.telegram.org/file")
	}

	/// The chat of `thread`, and its topic, as every method names them.
	fn chat(thread: &VendorThreadId) -> Result<Json> {
		let (chat, topic) = TelegramIds::place(thread)?;
		let mut arguments = json!({ "chat_id": chat });
		if let Some(topic) = topic {
			arguments["message_thread_id"] = topic.into();
		}
		arguments.xok()
	}

	/// Make one message where `place` is.
	async fn say(
		&self,
		place: Json,
		message: TelegramSend,
	) -> Result<VendorPostId> {
		let mut arguments = place;
		let sent = match message {
			TelegramSend::Text(TelegramMarkup { text, entities }) => {
				arguments["text"] = text.into();
				arguments["entities"] = serde_json::to_value(entities)?;
				let resend = Resend::Once { look: Self::LOOK };
				self.link
					.client()
					.call::<TelegramMessage>("sendMessage", &arguments, resend)
					.await?
			}
			TelegramSend::File {
				kind,
				name,
				media,
				caption,
			} => {
				if let Some(TelegramMarkup { text, entities }) = caption {
					arguments["caption"] = text.into();
					arguments["caption_entities"] =
						serde_json::to_value(entities)?;
				}
				let shown = self.share(&arguments, kind, &name, &media).await;
				match shown {
					// a picture too long, too wide or of no kind it shows
					Err(err)
						if kind != TelegramFileKind::Document
							&& Self::is_refused(
								&err,
								ApiFailureKind::Invalid,
							) =>
					{
						debug!("a file goes as a document: {err}");
						let kind = TelegramFileKind::Document;
						self.share(&arguments, kind, &name, &media).await?
					}
					shown => shown?,
				}
			}
		};
		TelegramIds::post(&sent)
	}

	/// Send a file, its arguments the fields of a form.
	async fn share(
		&self,
		arguments: &Json,
		kind: TelegramFileKind,
		name: &str,
		media: &MediaBytes,
	) -> Result<TelegramMessage> {
		let (method, field) = kind.method();
		let form = arguments
			.as_object()
			.into_iter()
			.flatten()
			.fold(Multipart::default(), |form, (name, value)| {
				let value = match value {
					Json::String(value) => value.clone(),
					value => value.to_string(),
				};
				form.with_part(MultipartPart::field(name, value))
			})
			.with_part(
				MultipartPart::new(media.clone())
					.with_name(field)
					.with_filename(name),
			);
		self.link
			.client()
			.submit(method, &form, Resend::Once { look: Self::LOOK })
			.await
	}

	fn is_refused(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// A group that goes on under another id as the contract says it, any other
	/// error as it is.
	fn explain(err: BevyError) -> BevyError {
		let moved = err
			.downcast_ref::<ApiError>()
			.filter(|err| err.failure.code == TelegramReader::MOVED)
			.and_then(|err| err.failure.field.as_ref()?.parse().ok())
			.and_then(|chat| TelegramIds::thread(chat, None).ok());
		match moved {
			Some(to) => VendorThreadError::Moved { to }.into(),
			None => err,
		}
	}
}

impl ProductProvider for TelegramThreads {
	fn id(&self) -> &'static str { Telegram::ID }
	fn describe(&self) -> String { self.link.describe() }
}

impl VendorThreadProvider for TelegramThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::List => {
				Some("no method lists the chats a bot is in")
			}
			VendorThreadAbility::History
			| VendorThreadAbility::OlderHistory => Some(
				"no method reads a chat back, each message being told of once",
			),
			VendorThreadAbility::Actors => Some(
				"`getChatAdministrators` names those who run a chat and no \
				 method names the rest",
			),
			VendorThreadAbility::Open => Some(
				"a person writes to a bot first, their chat then having their \
				 own id",
			),
			VendorThreadAbility::MarkRead => Some(
				"`readBusinessMessage` is for a person's own account, and a \
				 bot's chats show nothing read",
			),
			VendorThreadAbility::Keyed => {
				Some("`sendMessage` documents no key that has one made once")
			}
			VendorThreadAbility::ReplyTo
			| VendorThreadAbility::SendFiles
			| VendorThreadAbility::Revise
			| VendorThreadAbility::TellsRevisions
			| VendorThreadAbility::ShowTyping => None,
		}
	}

	fn text_limit(&self) -> TextLimit { TelegramSend::TEXT }

	fn me(&self) -> Reply<ThreadActor> {
		let link = self.link.clone();
		Box::pin(async move {
			let me = link.me().await?;
			ThreadActor::new_with_id(
				TelegramIds::actor(me.id)?,
				me.first_name.as_str(),
				ThreadActorKind::Agent,
			)
			.xok()
		})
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
			let mut sent = Vec::new();
			for message in TelegramSend::all(posts)? {
				let mut place = Self::chat(&thread)?;
				// the first of them answers, and the rest follow it
				if let Some(post) =
					reply_to.as_ref().filter(|_| sent.is_empty())
				{
					place["reply_parameters"] = json!({
						"message_id": TelegramIds::message(post)?.0,
						// an answer outlives its question
						"allow_sending_without_reply": true,
					});
				}
				match this.say(place, message).await {
					Ok(id) => sent.push(id),
					Err(err) if sent.is_empty() => {
						return Err(Self::explain(err));
					}
					Err(err) => {
						warn!("a part of a send to Telegram failed: {err}");
						return Err(
							VendorThreadError::partly_sent(sent, &err).into()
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
			let held = this
				.link
				.client()
				.call::<TelegramFile>(
					"getFile",
					&json!({ "file_id": file.reference }),
					Resend::Safe,
				)
				.await?;
			let path = held.file_path.ok_or_else(|| {
				bevyhow!("Telegram said nowhere to read the file")
			})?;
			let response = this
				.files
				.send("read file", Request::get(&path), Resend::Safe)
				.await?;
			// a picture is named no type but by where it is kept
			let media_type = file
				.media_type
				.unwrap_or_else(|| MediaType::from_path(&path));
			MediaBytes::new(media_type, response.body).xok()
		})
	}

	fn edit(
		&self,
		thread: VendorThreadId,
		post: VendorPostId,
		text: String,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let (message, is_caption) = TelegramIds::message(&post)?;
			let (chat, _) = TelegramIds::place(&thread)?;
			let limit = match is_caption {
				true => TelegramSend::CAPTION,
				false => TelegramSend::TEXT,
			};
			let TelegramMarkup { text, entities } =
				TelegramSend::write(&text, limit)?;
			let (method, arguments) = match is_caption {
				true => (
					"editMessageCaption",
					json!({
						"chat_id": chat,
						"message_id": message,
						"caption": text,
						"caption_entities": entities,
					}),
				),
				false => (
					"editMessageText",
					json!({
						"chat_id": chat,
						"message_id": message,
						"text": text,
						"entities": entities,
					}),
				),
			};
			let answer = this
				.link
				.client()
				.call::<Json>(method, &arguments, Resend::Safe)
				.await;
			match answer {
				// asked twice, its first answer having been lost
				Err(err) if TelegramReader::is_unchanged(&err) => OK,
				Err(err) => Err(Self::explain(err)),
				Ok(_) => OK,
			}
		})
	}

	fn delete(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let (message, _) = TelegramIds::message(&post)?;
			let (chat, _) = TelegramIds::place(&thread)?;
			this.link
				.client()
				.call::<Json>(
					"deleteMessage",
					&json!({ "chat_id": chat, "message_id": message }),
					Resend::Safe,
				)
				.await
				.map_err(Self::explain)?;
			OK
		})
	}

	/// For five seconds, or until the bot says something.
	fn show_typing(&self, thread: VendorThreadId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let mut arguments = Self::chat(&thread)?;
			arguments["action"] = "typing".into();
			this.link
				.client()
				.call::<Json>("sendChatAction", &arguments, Resend::Safe)
				.await
				.map_err(Self::explain)?;
			OK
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
			file_stem: Some("beds".into()),
		}
	}

	/// The method, name and words of each message `posts` make.
	fn made(posts: Vec<IntoPost>) -> Vec<(&'static str, String, String)> {
		TelegramSend::all(posts)
			.unwrap()
			.into_iter()
			.map(|message| match message {
				TelegramSend::Text(text) => {
					("sendMessage", String::new(), text.text)
				}
				TelegramSend::File {
					kind,
					name,
					caption,
					..
				} => (
					kind.method().0,
					name,
					caption.map(|held| held.text).unwrap_or_default(),
				),
			})
			.collect()
	}

	#[beet::test]
	fn words_go_with_the_first_file() {
		made(vec![
			"**where**".into(),
			file(MediaType::Png, 1),
			file(MediaType::Gif, 1),
			file(MediaType::Csv, 1),
		])
		.xpect_eq(vec![
			("sendPhoto", "beds.png".into(), "where".into()),
			("sendAnimation", "beds.gif".into(), String::new()),
			("sendDocument", "beds.csv".into(), String::new()),
		]);
		// so many are a message before it
		let long = "a".repeat(1_025);
		made(vec![long.as_str().into(), file(MediaType::Png, 1)])
			.len()
			.xpect_eq(2);
		// past what a photo may be
		let large = 10 * TelegramFileKind::MEGABYTE + 1;
		made(vec![file(MediaType::Png, large)])[0]
			.0
			.xpect_eq("sendDocument");
	}

	#[beet::test]
	fn refuses_what_is_too_much_or_nothing() {
		let refused = |posts| {
			TelegramSend::all(posts)
				.unwrap_err()
				.downcast_ref::<VendorThreadError>()
				.cloned()
		};
		// an emoji is two units, and a mark is none
		matches!(
			refused(vec!["🌱".repeat(2_049).as_str().into()]),
			Some(VendorThreadError::TooLong { .. })
		)
		.xpect_true();
		made(vec![format!("**{}**", "a".repeat(4_096)).as_str().into()])
			.len()
			.xpect_eq(1);
		refused(vec![file(MediaType::Png, 0)]).xpect_none();
		refused(vec!["  ".into()]).xpect_none();
	}
}
