//! [`LineThreads`], a channel's chats as [`VendorThreads`].
use crate::link::*;
use crate::prelude::*;
use crate::reader::*;
use crate::types::*;
use crate::words::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The people, groups and rooms a LINE Official Account talks with.
#[derive(Clone)]
pub(crate) struct LineThreads {
	pub link: LineLink,
	/// What reads a file LINE keeps.
	pub content: ApiClient,
	/// Reads one it does not.
	pub external: LinkedFiles,
}

impl LineThreads {
	/// How long LINE remembers a retry key
	/// ([Retrying an API request](https://developers.line.biz/en/docs/messaging-api/retrying-api-request/)).
	const KEPT_KEY: Duration = Duration::from_secs(24 * 60 * 60);
	/// How many profiles are asked for at once.
	const AT_ONCE: usize = 10;

	/// Answer the last thing heard with `message`, which LINE does not count
	/// ([Send reply message](https://developers.line.biz/en/reference/messaging-api/#send-reply-message)).
	///
	/// `None` where nothing was heard within the minute, so nothing was sent.
	async fn reply(
		&self,
		chat: &LineChat,
		message: &Json,
	) -> Result<Option<LineSentMessages>> {
		let Some(token) = self.link.take_reply_token(chat) else {
			return None.xok();
		};
		let request = Request::post("v2/bot/message/reply").with_json_body(
			&json!({ "replyToken": token, "messages": [message] }),
		)?;
		let resend = Resend::Once {
			look: "look in the chat, LINE taking no key with a reply",
		};
		let sent = self
			.link
			.client()
			.call("reply to message", request, resend)
			.await;
		match sent {
			Ok(sent) => Some(sent).xok(),
			Err(err) if LineReader::is_spent_reply(&err) => None.xok(),
			Err(err) => Err(err),
		}
	}

	/// Send `message` at any time, once for each `token`
	/// ([Send push message](https://developers.line.biz/en/reference/messaging-api/#send-push-message)).
	async fn push(
		&self,
		chat: &LineChat,
		message: &Json,
		token: &CallToken,
	) -> Result<LineSentMessages> {
		let request = Request::post("v2/bot/message/push")
			.with_header_raw(
				"x-line-retry-key",
				&token.vendor_key().to_string(),
			)
			.with_json_body(
				&json!({ "to": chat.id(), "messages": [message] }),
			)?;
		let resend = Resend::Keyed {
			until: Timestamp::now() + Self::KEPT_KEY,
		};
		self.link
			.client()
			.call("push message", request, resend)
			.await
	}

	/// What was kept of `post` as it was said, for it to be `done`.
	///
	/// # Errors
	/// Errors where nothing was, or its author has taken it back.
	async fn note(&self, post: &VendorPostId, done: &str) -> Result<LineNote> {
		match self.link.note(post.as_str()).await? {
			Some(note) if note.is_unsent => {
				bevybail!("`{post}` was taken back by whoever said it")
			}
			Some(note) => note.xok(),
			None => bevybail!(
				"LINE has a message {done} by a token it gives as the message \
				 is said, and none is kept of `{post}`"
			),
		}
	}
}

impl ProductProvider for LineThreads {
	fn id(&self) -> &'static str { Line::ID }
	fn describe(&self) -> String { self.link.describe() }
}

impl VendorThreadProvider for LineThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::List => {
				Some("no call lists the chats of an account")
			}
			VendorThreadAbility::History
			| VendorThreadAbility::OlderHistory => Some(
				"no call reads back a message, which the webhook tells of once",
			),
			VendorThreadAbility::Revise => {
				Some("no call edits a message or takes one back")
			}
			VendorThreadAbility::SendFiles => Some(
				"a picture, a video and a recording are sent as the public \
				 HTTPS address LINE is to read them from, no call takes the \
				 file, and there is no message for any other kind",
			),
			VendorThreadAbility::Keyed if self.link.has_free_replies() => Some(
				"a reply, which `free_replies` sends where it can, takes no \
				 retry key, only a push does",
			),
			VendorThreadAbility::Keyed
			| VendorThreadAbility::Actors
			| VendorThreadAbility::Open
			| VendorThreadAbility::ReplyTo
			| VendorThreadAbility::TellsRevisions
			| VendorThreadAbility::MarkRead
			| VendorThreadAbility::ShowTyping => None,
		}
	}

	fn text_limit(&self) -> TextLimit { LineWords::LIMIT }

	fn me(&self) -> Reply<ThreadActor> {
		let link = self.link.clone();
		Box::pin(async move {
			let me = link.me().await?;
			ThreadActor::new_with_id(
				VendorActor::id(Line::ID, &me.user_id)?,
				me.display_name.as_str(),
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
		token: CallToken,
	) -> Reply<Vec<VendorPostId>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. everything LINE could refuse, before any of it is sent
			let chat = LineChat::of(&thread)?;
			// the one bot a chat of several holds, which nothing mentions
			let account = match chat.is_shared() {
				true => Some(this.link.me().await?.user_id),
				false => None,
			};
			let words = LineWords::write(posts, &chat, account.as_deref())?;
			let quote = match &reply_to {
				// none for a kind of message LINE lets nobody quote
				Some(post) => this.note(post, "quoted").await?.quote_token,
				None => None,
			};
			let message = words.message(quote);
			// 2. as a reply where one is free, else as a push
			let sent = match this.reply(&chat, &message).await? {
				Some(sent) => sent,
				None => this.push(&chat, &message, &token).await?,
			};
			// 3. what each is quoted by, not being kept no reason to say it was
			// not sent
			let mut posts = Vec::new();
			for sent in sent.sent_messages {
				posts.push(sent.id()?);
				if let Err(err) = this.link.keep_sent(&sent).await {
					warn!("a message sent by LINE cannot be quoted: {err}");
				}
			}
			posts.xok()
		})
	}

	/// By [Get content](https://developers.line.biz/en/reference/messaging-api/#get-content),
	/// a long video being waited for a little.
	fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move {
			if file.reference.starts_with("https://") {
				let url = Url::parse(&file.reference)?;
				return this.external.read(&url).await;
			}
			let id = VendorPostId::parse(&file.reference)?;
			let request = Request::get(format!("v2/bot/message/{id}/content"));
			let response = this
				.content
				.send(LineReader::READ_FILE, request, Resend::Safe)
				.await?;
			let media_type = response
				.parts
				.headers
				.first_raw("content-type")
				.map(MediaType::from_content_type)
				.unwrap_or(MediaType::Bytes);
			MediaBytes::new(media_type, response.body).xok()
		})
	}

	/// Those of a group LINE names, the account not among them, or the one
	/// person of a chat.
	fn actors(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<ThreadActor>> {
		let this = self.clone();
		Box::pin(async move {
			let chat = LineChat::of(&thread)?;
			let Some(members) = chat.members() else {
				let person = this.link.profile(&chat, chat.id()).await?;
				return Paged::whole(vec![person]).xok();
			};
			#[derive(Deserialize)]
			#[serde(rename_all = "camelCase")]
			struct Members {
				member_ids: Vec<SmolStr>,
				next: Option<SmolStr>,
			}
			let mut request = Request::get(members);
			if let Some(page) = &page {
				request = request.with_param("start", page.as_str());
			}
			let Members { member_ids, next } = this
				.link
				.client()
				.call("list members", request, Resend::Safe)
				.await?;
			let people = member_ids.iter().map(|user| {
				let (link, chat) = (&this.link, &chat);
				async move { link.person(chat, user).await }
			});
			Paged {
				items: async_ext::try_join_all_bounded(Self::AT_ONCE, people)
					.await?,
				next: next.map(PageCursor::new),
			}
			.xok()
		})
	}

	/// Somebody's chat is their own id, whether or not they ever wrote.
	///
	/// # Errors
	/// Errors for one LINE will not name, whom a push would not reach either
	/// but where they never consented to be named.
	fn open(&self, actor: ActorId) -> Reply<VendorThread> {
		let this = self.clone();
		Box::pin(async move {
			let user = VendorActor::vendor_id(Line::ID, &actor)?;
			let chat = LineChat::of(&VendorThreadId::parse(&user)?)?;
			let person = this.link.profile(&chat, &user).await?;
			VendorThread {
				id: chat.thread()?,
				name: Some(person.name().into()),
				kind: chat.kind(),
			}
			.xok()
		})
	}

	fn mark_read(&self, _: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let note = this.note(&post, "marked read").await?;
			let Some(token) = note.read_token else {
				if note.is_own {
					bevybail!(
						"`{post}` is the account's own, and only what others \
						 say is marked read"
					);
				}
				bevybail!(
					"LINE gave no read token with `{post}`, which not every \
					 message comes with, so it cannot be marked read"
				);
			};
			let request = Request::post("v2/bot/chat/markAsRead")
				.with_json_body(&json!({ "markAsReadToken": token }))?;
			this.link
				.client()
				.call::<Json>("mark read", request, Resend::Safe)
				.await?;
			OK
		})
	}

	/// For twenty seconds, LINE's own default, or until something is sent
	/// ([Display a loading animation](https://developers.line.biz/en/docs/messaging-api/use-loading-indicator/)).
	fn show_typing(&self, thread: VendorThreadId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let chat = LineChat::of(&thread)?;
			if chat.is_shared() {
				bevybail!(
					"LINE shows typing to one person alone, never a group"
				);
			}
			let request = Request::post("v2/bot/chat/loading/start")
				.with_json_body(&json!({ "chatId": chat.id() }))?;
			this.link
				.client()
				.call::<Json>("show typing", request, Resend::Safe)
				.await?;
			OK
		})
	}
}
