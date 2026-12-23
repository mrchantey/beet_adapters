//! [`ChatThreads`], the spaces of a person as [`VendorThreads`].
use super::api::*;
use super::markup::*;
use super::product::*;
use super::types::*;
use crate::upload::GoogleUpload;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The spaces, group chats and direct messages one person reads and writes in,
/// and the threads within them.
#[derive(Clone)]
pub(super) struct ChatThreads {
	pub api: ChatApi,
}

impl ChatThreads {
	/// "Maximum 4 KB per message", from
	/// <https://developers.google.com/workspace/chat/limits>. Another page has
	/// it 32,000 bytes, text and cards together.
	const LONGEST: usize = 4_000;
	/// The `maxSize` of `media.upload` in the discovery document.
	const LARGEST: usize = 209_715_200;

	fn limit() -> TextLimit {
		TextLimit {
			bytes: Self::LONGEST,
			..default()
		}
	}

	/// `markdown` as Google takes it, refused where it is too long.
	fn write(markdown: &str) -> Result<String> {
		match Self::limit().exceeded_by(markdown) {
			Some(found) => Err(VendorThreadError::TooLong {
				limit: Self::limit(),
				found,
			}
			.into()),
			None => ChatMarkup::write(markdown).xok(),
		}
	}

	/// `posts` as the one message they are: its words, and each file by name.
	fn message(
		posts: Vec<IntoPost>,
	) -> Result<(String, Vec<(String, MediaBytes)>)> {
		let mut words = Vec::new();
		let mut files = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => words.push(text),
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes { bytes, .. }
					if bytes.len() > Self::LARGEST =>
				{
					return Err(VendorThreadError::FileTooLarge {
						limit: Self::LARGEST,
						found: bytes.len(),
					}
					.into());
				}
				IntoPost::Bytes {
					media_type,
					bytes,
					file_stem,
				} => {
					let stem = file_stem.as_deref().unwrap_or("file");
					let name = match media_type.extension() {
						Some(extension) => format!("{stem}.{extension}"),
						None => stem.to_string(),
					};
					files.push((name, MediaBytes::new(media_type, bytes)));
				}
				_ => bevybail!("Google Chat is sent a text, a url or a file"),
			}
		}
		(Self::write(&words.join("\n\n"))?, files).xok()
	}

	/// Keep a file for a message to hold, which nobody sees until one does
	/// ([Upload media](https://developers.google.com/workspace/chat/upload-media-attachments)).
	async fn upload(
		&self,
		space: &str,
		name: &str,
		file: &MediaBytes,
	) -> Result<serde_json::Value> {
		let request = GoogleUpload::whole(
			HttpMethod::Post,
			Url::coerce("upload/v1/spaces")
				.push(space)
				.push("attachments:upload"),
			&json!({ "filename": name }),
			&file.media_type().to_string(),
			file.bytes(),
		)?;
		self.api
			.write("upload attachment", request)
			.await?
			.json::<serde_json::Value>()
	}

	fn post_path(thread: &VendorThreadId, post: &VendorPostId) -> Result<Url> {
		let (space, _) = ChatIds::place(thread)?;
		ChatApi::path(&space, ["messages", post.as_str()]).xok()
	}
}

impl ProductProvider for ChatThreads {
	fn id(&self) -> &'static str { GoogleChat::ID }
	fn describe(&self) -> String {
		format!("google_chat `{}`", self.api.account())
	}
}

impl VendorThreadProvider for ChatThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::ShowTyping => {
				Some("the api has no method that shows somebody typing")
			}
			_ => None,
		}
	}

	fn text_limit(&self) -> TextLimit { Self::limit() }

	fn me(&self) -> Reply<Actor> {
		let this = self.clone();
		Box::pin(async move {
			let me = this.api.me().await?;
			Actor::new_with_id(
				ChatIds::actor(&me.id)?,
				me.email.as_ref().unwrap_or(&me.id).as_str(),
				ActorKind::Agent,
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
			let (space, beneath) = ChatIds::place(&thread)?;
			let (text, files) = Self::message(posts)?;
			let mut message = json!({
				"text": text,
				"markupSyntax": ChatMarkup::SYNTAX,
			});
			// 1. what it quotes, by the version of it that stands
			if let Some(quoted) = &reply_to {
				let quoted = this.api.message(&space, quoted.as_str()).await?;
				message["quotedMessageMetadata"] = json!({
					"name": quoted.name,
					"lastUpdateTime": quoted.version(),
				});
			}
			// 2. its files
			let mut attached = Vec::with_capacity(files.len());
			for (name, file) in &files {
				attached.push(this.upload(&space, name, file).await?);
			}
			if !attached.is_empty() {
				message["attachment"] = attached.into();
			}
			// 3. the message, made once for each `requestId`
			let mut request =
				Request::post(ChatApi::path(&space, ["messages"]))
					.with_param("requestId", &token.vendor_key().to_string());
			if let Some(beneath) = &beneath {
				message["thread"] =
					json!({ "name": ChatApi::thread_name(&space, beneath) });
				// the thread is passed over where this does not say so
				request = request
					.with_param("messageReplyOption", "REPLY_MESSAGE_OR_FAIL");
			}
			let sent = this
				.api
				.write("send message", request.with_json_body(&message)?)
				.await?
				.json::<ChatNamed>()?;
			vec![VendorPostId::parse(ChatIds::last(&sent.name))?].xok()
		})
	}

	fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move {
			if let Some(id) = file.reference.strip_prefix(ChatAttachment::DRIVE)
			{
				bevybail!(
					"the file is `{id}` in Google Drive, which `<GoogleDrive/>` \
					 reads"
				);
			}
			// a name of several parts, none of which leaves the folder it is in
			let segments = file.reference.split('/').collect::<Vec<_>>();
			if segments.iter().any(|part| matches!(*part, "" | "." | "..")) {
				bevybail!("`{}` is no file of Google Chat's", file.reference);
			}
			let path = segments
				.into_iter()
				.fold(Url::coerce("v1/media"), Url::push);
			let bytes = this
				.api
				.bytes(Request::get(path).with_param("alt", "media"))
				.await?;
			let media_type = file.media_type.unwrap_or(MediaType::Bytes);
			MediaBytes::new(media_type, bytes).xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let this = self.clone();
		Box::pin(async move {
			// who is in each direct one is asked after
			let held = this.api.spaces(page, 50).await?;
			let mut items = Vec::with_capacity(held.items.len());
			for space in &held.items {
				if space.is_direct() {
					this.api.other(space.id()).await?;
				}
				items.push(this.api.thread(space, None).await?);
			}
			Paged {
				items,
				next: held.next,
			}
			.xok()
		})
	}

	/// A space without what is said in the threads beneath its messages, or
	/// one of those with the message it hangs from first.
	fn history(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<VendorPost>> {
		let this = self.clone();
		Box::pin(async move {
			let (space, beneath) = ChatIds::place(&thread)?;
			let held =
				this.api.messages(&space, beneath.as_deref(), page).await?;
			let mut items = Vec::with_capacity(held.items.len());
			for message in held.items.iter().filter(|message| {
				message.is_said()
					&& (beneath.is_some() || !message.thread_reply)
			}) {
				items.push(this.api.post(&space, message).await?);
			}
			Paged {
				items,
				next: held.next,
			}
			.xok()
		})
	}

	/// Everybody in the space, whoever has spoken in a thread of it.
	fn actors(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<Actor>> {
		let this = self.clone();
		Box::pin(async move {
			let (space, _) = ChatIds::place(&thread)?;
			let held = this.api.members(&space, page).await?;
			let mut items = Vec::with_capacity(held.items.len());
			for user in &held.items {
				items.push(this.api.actor(user).await?);
			}
			Paged {
				items,
				next: held.next,
			}
			.xok()
		})
	}

	/// "If a DM already exists between two users, the existing DM is returned"
	/// ([spaces.setup](https://developers.google.com/workspace/chat/api/reference/rest/v1/spaces/setup)).
	fn open(&self, actor: ActorId) -> Reply<VendorThread> {
		let this = self.clone();
		Box::pin(async move {
			let user = format!("users/{}", ChatIds::user(&actor)?);
			let request =
				Request::post("v1/spaces:setup").with_json_body(&json!({
					"space": {
						"spaceType": "DIRECT_MESSAGE",
						"singleUserBotDm": false,
					},
					"memberships": [
						{ "member": { "name": user, "type": "HUMAN" } },
					],
				}))?;
			let space = this
				.api
				.write("set up space", request)
				.await?
				.json::<ChatSpace>()?;
			this.api.thread(&space, None).await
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
			// naming `markupSyntax` in the mask is an error
			let request = Request::patch(Self::post_path(&thread, &post)?)
				.with_param("updateMask", "text")
				.with_json_body(&json!({
					"text": Self::write(&text)?,
					"markupSyntax": ChatMarkup::SYNTAX,
				}))?;
			this.api.write("edit message", request).await?;
			OK
		})
	}

	/// One with answers beneath it is refused, rather than taking what others
	/// said along.
	fn delete(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let request = Request::delete(Self::post_path(&thread, &post)?);
			this.api.write("delete message", request).await?;
			OK
		})
	}

	/// Google keeps a time, so that of the message is read first.
	fn mark_read(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let (space, beneath) = ChatIds::place(&thread)?;
			let message = this.api.message(&space, post.as_str()).await?;
			let path = Url::coerce("v1/users/me/spaces").push(space);
			let path = match beneath {
				Some(thread) => {
					path.push("threads").push(thread).push("threadReadState")
				}
				None => path.push("spaceReadState"),
			};
			let request = Request::patch(path)
				.with_param("updateMask", "lastReadTime")
				.with_json_body(
					&json!({ "lastReadTime": message.create_time }),
				)?;
			this.api.write("mark read", request).await?;
			OK
		})
	}
}
