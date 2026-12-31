//! [`SlackThreads`], a workspace's channels as [`VendorThreads`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// The channels, threads and direct messages one app reads and writes in.
#[derive(Clone)]
pub(crate) struct SlackThreads {
	link: SlackLink,
	/// Where files are kept, which wants the app's token.
	kept: ApiClient,
	/// The same place, at an address made for one upload.
	uploads: ApiClient,
}

/// One message to be made.
struct SlackSend {
	/// Its words, as Slack takes them.
	text: String,
	/// Each file by its name.
	files: Vec<(String, MediaBytes)>,
}

impl SlackThreads {
	/// "For best results, limit the number of characters in the `text` field to
	/// 4,000 characters", from
	/// <https://docs.slack.dev/reference/methods/chat.postMessage#truncating>.
	/// It takes 40,000 before it cuts any off, so what escaping adds fits.
	const LONGEST: usize = 4_000;
	/// How often, and how many times, to ask for the message a file is in.
	const SHARED_EVERY: Duration = Duration::from_millis(500);
	const SHARED_ASKS: usize = 20;
	/// Where what became of a send would show.
	const LOOK: &'static str = "look in the channel";

	/// <https://docs.slack.dev/messaging/working-with-files#download>
	pub fn files_base() -> Result<Url> { Url::parse("https://files.slack.com") }

	pub fn new(link: SlackLink, kept: ApiClient, uploads: ApiClient) -> Self {
		Self {
			link,
			kept,
			uploads,
		}
	}

	fn limit() -> TextLimit {
		TextLimit {
			chars: Self::LONGEST,
			..default()
		}
	}

	/// `markdown` as Slack takes it, refused where it is too long.
	fn write(markdown: &str) -> Result<String> {
		match Self::limit().exceeded_by(markdown) {
			Some(found) => Err(VendorThreadError::TooLong {
				limit: Self::limit(),
				found,
			}
			.into()),
			None => SlackMarkup::write(markdown).xok(),
		}
	}

	/// `posts` as the one message they are.
	fn message(posts: Vec<IntoPost>) -> Result<SlackSend> {
		let mut words = Vec::new();
		let mut files = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => words.push(text),
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes { bytes, .. } if bytes.is_empty() => {
					bevybail!("Slack takes no empty file")
				}
				IntoPost::Bytes {
					media_type,
					bytes,
					file_stem,
				} => {
					let name =
						VendorFile::name(&media_type, file_stem.as_deref());
					files.push((name, MediaBytes::new(media_type, bytes)));
				}
				_ => bevybail!("Slack is sent a text, a url or a file"),
			}
		}
		SlackSend {
			text: Self::write(&words.join("\n\n"))?,
			files,
		}
		.xok()
	}

	/// The path of `url` where Slack keeps files, refused for any other place,
	/// an app being free to name one.
	fn path(url: &str) -> Result<&str> {
		url.strip_prefix("https://files.slack.com/").ok_or_else(|| {
			bevyhow!("the file is kept somewhere else than Slack")
		})
	}

	/// Post `text`, answering every message Slack makes of it.
	async fn say(
		&self,
		channel: &str,
		beneath: Option<&str>,
		text: String,
	) -> Result<Vec<VendorPostId>> {
		#[derive(Deserialize)]
		struct Answer {
			ts: SmolStr,
			/// Each message of a text it split, in order.
			#[serde(default)]
			split_message_timestamps: Vec<SmolStr>,
		}
		let mut arguments = json!({ "channel": channel, "text": text });
		if let Some(beneath) = beneath {
			arguments["thread_ts"] = beneath.into();
		}
		let answer = self
			.link
			.client()
			.write::<Answer>("chat.postMessage", &arguments, Resend::Once {
				look: Self::LOOK,
			})
			.await?;
		match answer.split_message_timestamps.is_empty() {
			true => vec![SlackIds::post(&answer.ts)?],
			false => answer
				.split_message_timestamps
				.iter()
				.map(|ts| SlackIds::post(ts))
				.collect::<Result<_>>()?,
		}
		.xok()
	}

	/// Share `files` with `text` over them, in the three steps of
	/// <https://docs.slack.dev/messaging/working-with-files#uploading_files>.
	async fn share(
		&self,
		channel: &str,
		beneath: Option<&str>,
		text: String,
		files: Vec<(String, MediaBytes)>,
	) -> Result<VendorPostId> {
		#[derive(Deserialize)]
		struct Address {
			upload_url: String,
			file_id: SmolStr,
		}
		#[derive(Deserialize)]
		struct Answer {
			files: Vec<SlackFile>,
		}
		// 1. each file, which nobody sees yet
		let client = self.link.client();
		let mut shared = Vec::new();
		for (name, file) in files {
			let address = client
				.submit::<Address>(
					"files.getUploadURLExternal",
					&[
						("filename", name.as_str()),
						("length", &file.len().to_string()),
					],
					Resend::Safe,
				)
				.await?;
			let request = Request::post(Self::path(&address.upload_url)?)
				.with_content_type(MediaType::Bytes)
				.with_body(file.bytes().to_vec());
			self.uploads
				.send("upload file", request, Resend::Safe)
				.await?;
			shared.push(json!({ "id": address.file_id, "title": name }));
		}
		// 2. the message they are in
		let mut arguments = json!({ "files": shared, "channel_id": channel });
		if !text.trim().is_empty() {
			arguments["initial_comment"] = text.into();
		}
		if let Some(beneath) = beneath {
			arguments["thread_ts"] = beneath.into();
		}
		let answer = client
			.write::<Answer>(
				"files.completeUploadExternal",
				&arguments,
				Resend::Once { look: Self::LOOK },
			)
			.await?;
		// 3. its id, which the answer may be too early to say. The message is
		// made by now, so nothing failing here is a refusal of the send
		let Some(file) = answer.files.into_iter().next() else {
			bevybail!("Slack answered none of the files it was given");
		};
		let why = match self.message_of(file, channel).await {
			Ok(Some(ts)) => return SlackIds::post(&ts),
			Ok(None) => "no message holds them yet".to_string(),
			Err(err) => format!("their message could not be asked for: {err}"),
		};
		Err(ApiError {
			product: Slack::ID.into(),
			action: "files.completeUploadExternal".into(),
			failure: ApiFailure::new(
				ApiFailureKind::OutcomeUnknown,
				format!("the files were taken and {why}: {}", Self::LOOK),
			),
		}
		.into())
	}

	/// The `ts` of the message in `channel` holding `file`, `None` where Slack
	/// has made none in time.
	async fn message_of(
		&self,
		mut file: SlackFile,
		channel: &str,
	) -> Result<Option<SmolStr>> {
		for asked in 0..Self::SHARED_ASKS {
			if let Some(ts) = file.shared_in(channel) {
				return Some(ts.clone()).xok();
			}
			if asked > 0 {
				Self::wait().await;
			}
			file = self.file(&file.id).await?;
		}
		None.xok()
	}

	/// Wait to ask again, the future `Send` on every target: a js timer is
	/// polled only on the thread that made it.
	async fn wait() {
		let wait = time_ext::sleep(Self::SHARED_EVERY);
		cfg_if! {
			if #[cfg(target_arch = "wasm32")] {
				beet::exports::SendWrapper::new(wait).await;
			} else {
				wait.await;
			}
		}
	}

	async fn file(&self, id: &str) -> Result<SlackFile> {
		#[derive(Deserialize)]
		struct Answer {
			file: SlackFile,
		}
		self.link
			.client()
			.read::<Answer>("files.info", &[("file", id)])
			.await?
			.file
			.xok()
	}
}

impl ProductProvider for SlackThreads {
	fn id(&self) -> &'static str { Slack::ID }
	fn describe(&self) -> String { format!("slack `{}`", self.link.account()) }
}

impl VendorThreadProvider for SlackThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::ReplyTo => Some(
				"a message answers another by being said in the thread beneath \
				 it, which is a thread of its own to send to",
			),
			// `duplicate_message_not_found` hints at `client_msg_id`, which is
			// no documented argument
			VendorThreadAbility::Keyed => Some(
				"`chat.postMessage` documents no argument that has a message \
				 made once",
			),
			VendorThreadAbility::ShowTyping => Some(
				"a bot has no typing indicator: `assistant.threads.setStatus` \
				 is shown in a thread and never in a channel",
			),
			_ => None,
		}
	}

	fn text_limit(&self) -> TextLimit { Self::limit() }

	fn me(&self) -> Reply<ThreadActor> {
		let this = self.clone();
		Box::pin(async move {
			let me = this.link.me().await?;
			ThreadActor::new_with_id(
				SlackIds::actor(&me.user_id)?,
				me.user.as_str(),
				ThreadActorKind::Agent,
			)
			.xok()
		})
	}

	fn send(
		&self,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		_: Option<VendorPostId>,
		_: CallToken,
	) -> Reply<Vec<VendorPostId>> {
		let this = self.clone();
		Box::pin(async move {
			let (channel, beneath) = SlackIds::place(&thread)?;
			let SlackSend { text, files } = Self::message(posts)?;
			match files.is_empty() {
				true => this.say(&channel, beneath.as_deref(), text).await,
				false => vec![
					this.share(&channel, beneath.as_deref(), text, files)
						.await?,
				]
				.xok(),
			}
		})
	}

	fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move {
			// asked again, a file of another workspace's saying nothing more
			// than its id
			let file = this.file(&file.reference).await?;
			let url = file
				.url_private
				.as_deref()
				.filter(|_| !file.is_external)
				.ok_or_else(|| {
					bevyhow!("the file is kept somewhere else than Slack")
				})?;
			let response = this
				.kept
				.send("read file", Request::get(Self::path(url)?), Resend::Safe)
				.await?;
			// a page saying to sign in is no file
			if let Some(size) = file.size
				&& size != response.body.len() as u64
			{
				bevybail!(
					"Slack answered {} bytes of a file of {size}: does the app \
					 have `files:read`?",
					response.body.len()
				);
			}
			let media_type = file
				.mimetype
				.as_deref()
				.filter(|mimetype| !mimetype.is_empty())
				.map(MediaType::from)
				.unwrap_or(MediaType::Bytes);
			MediaBytes::new(media_type, response.body).xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let this = self.clone();
		Box::pin(async move {
			let held = this.link.channels(page).await?;
			let mut items = Vec::with_capacity(held.items.len());
			for channel in &held.items {
				items.push(this.link.thread(channel, None).await?);
			}
			Paged {
				items,
				next: held.next,
			}
			.xok()
		})
	}

	/// A channel a page at a time, and the thread beneath a message whole, with
	/// that message first: Slack tells one oldest first.
	fn history(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<VendorPost>> {
		let this = self.clone();
		Box::pin(async move {
			let (channel, beneath) = SlackIds::place(&thread)?;
			let held = match beneath {
				Some(beneath) => Paged::whole(
					this.link.replies(&channel, &beneath, None).await?,
				),
				None => {
					let mut held = this.link.messages(&channel, page).await?;
					// told newest first
					held.items.reverse();
					held
				}
			};
			let mut items = Vec::with_capacity(held.items.len());
			for message in held.items.iter().filter(|message| message.is_said())
			{
				items.push(this.link.post(&channel, message).await?);
			}
			Paged {
				items,
				next: held.next,
			}
			.xok()
		})
	}

	/// Everybody in the channel, whoever has spoken in a thread of it.
	fn actors(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<ThreadActor>> {
		let this = self.clone();
		Box::pin(async move {
			let (channel, _) = SlackIds::place(&thread)?;
			// each is asked after, a hundred or so a minute
			let mut params =
				vec![("channel", channel.as_str()), ("limit", "100")];
			if let Some(page) = &page {
				params.push(("cursor", page.as_str()));
			}
			let answer = this
				.link
				.client()
				.read::<SlackMembers>("conversations.members", &params)
				.await?;
			let mut items = Vec::with_capacity(answer.members.len());
			for member in &answer.members {
				items.push(this.link.actor(member).await?);
			}
			Paged {
				items,
				next: answer.response_metadata.and_then(SlackPaging::next),
			}
			.xok()
		})
	}

	fn open(&self, actor: ActorId) -> Reply<VendorThread> {
		#[derive(Deserialize)]
		struct Answer {
			channel: SlackChannel,
		}
		let this = self.clone();
		Box::pin(async move {
			let user = SlackIds::user(&actor)?;
			let answer = this
				.link
				.client()
				.write::<Answer>(
					"conversations.open",
					&json!({ "users": user, "return_im": true }),
					Resend::Safe,
				)
				.await?;
			let channel = SlackChannel {
				is_im: true,
				user: Some(user),
				..answer.channel
			};
			this.link.remember([channel.clone()]);
			this.link.thread(&channel, None).await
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
			let (channel, _) = SlackIds::place(&thread)?;
			this.link
				.client()
				.write::<serde_json::Value>(
					"chat.update",
					&json!({
						"channel": channel,
						"ts": post.as_str(),
						"text": Self::write(&text)?,
						// as a new message is read, which it is not by default
						"parse": "none",
					}),
					Resend::Safe,
				)
				.await?;
			OK
		})
	}

	fn delete(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let (channel, _) = SlackIds::place(&thread)?;
			this.link
				.client()
				.write::<serde_json::Value>(
					"chat.delete",
					&json!({ "channel": channel, "ts": post.as_str() }),
					Resend::Safe,
				)
				.await?;
			OK
		})
	}

	fn mark_read(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let (channel, beneath) = SlackIds::place(&thread)?;
			if beneath.is_some() {
				bevybail!(
					"Slack marks how far a channel is read, never a thread \
					 beneath one of its messages"
				);
			}
			this.link
				.client()
				.write::<serde_json::Value>(
					"conversations.mark",
					&json!({ "channel": channel, "ts": post.as_str() }),
					Resend::Safe,
				)
				.await?;
			OK
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The token goes to no address an app chose.
	#[beet::test]
	fn a_file_is_asked_for_nowhere_else() {
		SlackThreads::path("https://files.slack.com/files-pri/T1-F1/cat.png")
			.unwrap()
			.xpect_eq("files-pri/T1-F1/cat.png");
		for url in [
			"https://example.com/cat.png",
			"https://files.slack.com.example.com/cat.png",
			"http://files.slack.com/cat.png",
		] {
			SlackThreads::path(url).unwrap_err();
		}
	}

	/// The words go once, over the files.
	#[beet::test]
	fn files_share_a_message() {
		let file = || IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: vec![1, 2, 3],
			file_stem: None,
		};
		let send =
			SlackThreads::message(vec!["**look**".into(), file(), file()])
				.unwrap();
		send.text.xpect_eq("*look*");
		send.files.len().xpect_eq(2);
		send.files[0].0.as_str().xpect_eq("file.png");
	}
}
