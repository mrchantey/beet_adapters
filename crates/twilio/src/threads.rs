//! [`TwilioThreads`], an account's conversations as [`VendorThreads`].
use crate::link::*;
use crate::prelude::*;
use crate::reader::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The conversations of an account.
#[derive(Clone)]
pub(crate) struct TwilioThreads {
	pub link: TwilioLink,
	/// Where files are put, and asked after.
	pub media: ApiClient,
	/// Where each is read.
	pub files: LinkedFiles,
}

/// What is to be said, the words first.
#[derive(Debug, Default)]
struct TwilioSend {
	text: String,
	files: Vec<MediaBytes>,
}

impl TwilioSend {
	/// "The content of the message, can be up to 1,600 characters long", from
	/// <https://www.twilio.com/docs/conversations-classic/api/conversation-message-resource#create-a-conversationmessage-resource>,
	/// counted the way that is never fewer.
	const TEXT: TextLimit = TextLimit {
		utf16: 1_600,
		..TextLimit::UNLIMITED
	};

	/// `markdown` as words alone, refused where they are too many. A text
	/// message shows no markup, and a page saying what a chat shows is not to be
	/// had.
	fn words(markdown: &str) -> Result<String> {
		let text = PostMarkup::parse(markdown).to_plain();
		match Self::TEXT.exceeded_by(&text) {
			Some(found) => Err(VendorThreadError::TooLong {
				limit: Self::TEXT,
				found,
			}
			.into()),
			None => text.xok(),
		}
	}

	fn read(posts: Vec<IntoPost>) -> Result<Self> {
		let mut words = Vec::new();
		let mut files = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => words.push(text),
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes { bytes, .. } if bytes.is_empty() => {
					bevybail!("Twilio is sent no empty file")
				}
				IntoPost::Bytes {
					media_type, bytes, ..
				} => files.push(MediaBytes::new(media_type, bytes)),
				_ => bevybail!("Twilio is sent a text, a url or a file"),
			}
		}
		let text = Self::words(&words.join("\n\n"))?;
		if text.trim().is_empty() && files.is_empty() {
			bevybail!("there is nothing to send");
		}
		Self { text, files }.xok()
	}

	/// The largest file all of `people` are sent, by
	/// <https://www.twilio.com/docs/conversations-classic/conversations-limits#media-limits>.
	/// A larger one is taken, and quietly kept from whoever is texted.
	fn largest_file(people: &[TwilioParticipant]) -> usize {
		const MEGABYTE: usize = 1024 * 1024;
		people
			.iter()
			.filter_map(TwilioParticipant::texted)
			.map(|address| match address.starts_with("whatsapp:") {
				true => 16 * MEGABYTE,
				false => 5 * MEGABYTE,
			})
			.min()
			.unwrap_or(150 * MEGABYTE)
	}
}

/// One of a service's files, by
/// <https://www.twilio.com/docs/conversations-classic/api/media-resource#properties>.
#[derive(Deserialize)]
struct StoredMedia {
	sid: SmolStr,
	#[serde(default)]
	links: MediaLinks,
}

#[derive(Default, Deserialize)]
struct MediaLinks {
	/// Signed, for five minutes.
	#[serde(default)]
	content_direct_temporary: Option<SmolStr>,
}

impl TwilioThreads {
	/// Where what became of a send would show.
	const LOOK: &'static str = "look in the conversation";
	/// How many conversations are listed at once, who is in each being asked.
	const PAGE: usize = 20;

	/// <https://www.twilio.com/docs/conversations-classic/api/media-resource>
	pub fn media_base() -> Result<Url> {
		Url::parse("https://mcs.us1.twilio.com/v1")
	}

	/// Refuse to change what somebody was texted, who would keep it as it was.
	async fn check_revisable(&self, conversation: &str) -> Result {
		let people = self.link.everybody(conversation).await?;
		match people.iter().find_map(TwilioParticipant::texted) {
			Some(address) => bevybail!(
				"`{address}` was texted this, and a text can be neither \
				 changed nor taken back"
			),
			None => OK,
		}
	}

	fn message_path(&self, conversation: &str, message: &str) -> Url {
		self.link
			.path(&["Conversations", conversation, "Messages", message])
	}

	/// Keep a file with the service, for a message to hold.
	async fn upload(&self, file: MediaBytes) -> Result<SmolStr> {
		let service = self.link.service().await?;
		let path = TwilioClient::path(&["Services", &service, "Media"]);
		let request = Request::post(path)
			.with_header_raw("content-type", file.media_type().as_str())
			.with_header_raw("content-size", &file.bytes().len().to_string())
			.with_body(file.bytes().clone());
		self.media
			.send("upload file", request, Resend::Safe)
			.await?
			.json::<StoredMedia>()?
			.sid
			.xok()
	}

	/// Make one message, by
	/// <https://www.twilio.com/docs/conversations-classic/api/conversation-message-resource#create-a-conversationmessage-resource>.
	async fn say(
		&self,
		conversation: &str,
		holds: (&str, &str),
	) -> Result<VendorPostId> {
		let path = self.link.path(&["Conversations", conversation, "Messages"]);
		let made = self
			.link
			.client()
			.post::<TwilioMessage>(
				"send message",
				path,
				&[("Author", &self.link.author), holds],
				Resend::Once { look: Self::LOOK },
			)
			.await?;
		VendorPostId::parse(&made.sid)
	}

	/// The conversation `person` is alone in with the account, and through
	/// `proxy` where they are texted, by
	/// <https://www.twilio.com/docs/conversations-classic/api/participant-conversation-resource>.
	async fn direct_with(
		&self,
		person: &str,
		proxy: Option<&str>,
	) -> Result<Option<VendorThread>> {
		let field = match proxy {
			Some(_) => "Address",
			None => "Identity",
		};
		let mut page = None;
		loop {
			let held = self
				.link
				.client()
				.page::<TwilioMembership>(
					"list conversations of a participant",
					self.link
						.path(&["ParticipantConversations"])
						.with_param(field, person),
					50,
					page,
				)
				.await?;
			for held in held.items {
				let through = held
					.participant_messaging_binding
					.and_then(|binding| binding.proxy_address);
				if held.conversation_state == "closed"
					|| (proxy.is_some() && through.as_deref() != proxy)
				{
					continue;
				}
				let thread = self
					.link
					.thread(
						&held.conversation_sid,
						held.conversation_friendly_name,
					)
					.await?;
				if thread.kind == VendorThreadKind::Direct {
					return thread.xsome().xok();
				}
			}
			page = held.next;
			if page.is_none() {
				return None.xok();
			}
		}
	}

	/// The account's own address that `person` is texted from, in the same
	/// channel as theirs, `None` for somebody in the account's own chat.
	fn proxy_for(&self, person: &str) -> Result<Option<String>> {
		let (channel, address) = match person.rsplit_once(':') {
			Some((channel, address)) => (format!("{channel}:"), address),
			None => (String::new(), person),
		};
		if !TwilioLink::is_number(address) {
			return None.xok();
		}
		match &self.link.number {
			Some(number) => format!("{channel}{number}").xsome().xok(),
			None => bevybail!(
				"name the number to write to `{person}` from, as the tag's \
				 `number`"
			),
		}
	}

	async fn create_with(
		&self,
		person: &str,
		proxy: Option<&str>,
	) -> Result<VendorThread> {
		let link = &self.link;
		let made = link
			.client()
			.post::<TwilioConversation>(
				"create conversation",
				link.path(&["Conversations"]),
				&[],
				Resend::Once {
					look: "look in the list of conversations",
				},
			)
			.await?;
		let fields = match proxy {
			Some(proxy) => vec![
				("MessagingBinding.Address", person),
				("MessagingBinding.ProxyAddress", proxy),
			],
			None => vec![("Identity", person)],
		};
		let joined = link
			.client()
			.post::<Json>(
				"add participant",
				link.path(&["Conversations", &made.sid, "Participants"]),
				&fields,
				Resend::Once { look: Self::LOOK },
			)
			.await;
		if let Err(err) = joined {
			// one with nobody in it is no thread
			let path = link.path(&["Conversations", &made.sid]);
			if let Err(err) =
				link.client().delete("remove conversation", path).await
			{
				warn!("an empty conversation is left at Twilio: {err}");
			}
			return Err(Self::explain(err, person));
		}
		link.thread(&made.sid, made.friendly_name).await
	}

	/// Two numbers talk in one conversation at a time, so one of several people
	/// keeps them from another.
	fn explain(err: BevyError, person: &str) -> BevyError {
		let is_in_use = err
			.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.code == TwilioReader::PAIR_IN_USE);
		match is_in_use {
			true => bevyhow!(
				"`{person}` is in a conversation with others through this \
				 number, which they can be in only one of: {err}"
			),
			false => err,
		}
	}
}

impl ProductProvider for TwilioThreads {
	fn id(&self) -> &'static str { Twilio::ID }
	fn describe(&self) -> String { self.link.describe() }
}

impl VendorThreadProvider for TwilioThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::ReplyTo => {
				Some("a message has no field for one it answers")
			}
			VendorThreadAbility::TellsRevisions => Some(
				"a conversation is asked what was said in it, and lists no \
				 change to what was",
			),
			VendorThreadAbility::MarkRead => Some(
				"how far was read is kept for each participant, and this \
				 posts without being one",
			),
			VendorThreadAbility::ShowTyping => {
				Some("typing is shown by the client sdks alone")
			}
			VendorThreadAbility::Keyed => Some(
				"creating a message documents no key that has it made once",
			),
			VendorThreadAbility::List
			| VendorThreadAbility::History
			| VendorThreadAbility::OlderHistory
			| VendorThreadAbility::Actors
			| VendorThreadAbility::Open
			| VendorThreadAbility::SendFiles
			| VendorThreadAbility::Revise => None,
		}
	}

	fn text_limit(&self) -> TextLimit { TwilioSend::TEXT }

	fn me(&self) -> Reply<ThreadActor> {
		let link = self.link.clone();
		Box::pin(
			async move { link.actor(&link.author, ThreadActorKind::Agent) },
		)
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
			let conversation = TwilioLink::conversation_of(&thread)?;
			let TwilioSend { text, files } = TwilioSend::read(posts)?;
			// 1. every file, so nothing is said where one is refused
			if !files.is_empty() {
				let people = this.link.everybody(&conversation).await?;
				let limit = TwilioSend::largest_file(&people);
				if let Some(found) = files
					.iter()
					.map(|file| file.bytes().len())
					.find(|found| *found > limit)
				{
					return Err(VendorThreadError::FileTooLarge {
						limit,
						found,
					}
					.into());
				}
			}
			let mut messages = Vec::new();
			if !text.trim().is_empty() {
				messages.push(("Body", SmolStr::from(text)));
			}
			for file in files {
				messages.push(("MediaSid", this.upload(file).await?));
			}
			// 2. each a message of its own, since whoever is texted is sent the
			// one file and none of the words beside it
			let mut sent = Vec::new();
			for (field, value) in messages {
				match this.say(&conversation, (field, &value)).await {
					Ok(id) => sent.push(id),
					Err(err) if sent.is_empty() => return Err(err),
					Err(err) => {
						warn!("a part of a send to Twilio failed: {err}");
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
			let service = this.link.service().await?;
			let path = TwilioClient::path(&[
				"Services",
				&service,
				"Media",
				&file.reference,
			]);
			let url = this
				.media
				.send("get file", Request::get(path), Resend::Safe)
				.await?
				.json::<StoredMedia>()?
				.links
				.content_direct_temporary
				.ok_or_else(|| bevyhow!("Twilio names no file to read"))?;
			let held = this.files.read(&Url::parse(url)?).await?;
			match file.media_type {
				Some(media_type) => {
					MediaBytes::new(media_type, held.bytes().clone())
				}
				None => held,
			}
			.xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let link = self.link.clone();
		Box::pin(async move {
			let held = link.conversations(Self::PAGE, page).await?;
			let mut items = Vec::with_capacity(held.items.len());
			for held in held.items {
				items.push(link.thread(&held.sid, held.friendly_name).await?);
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
		page: Option<PageCursor>,
	) -> Reply<Paged<VendorPost>> {
		let link = self.link.clone();
		Box::pin(async move {
			let conversation = TwilioLink::conversation_of(&thread)?;
			let mut held = link
				.messages(&conversation, page)
				.await?
				.try_map(|message| link.post(message))?;
			held.items.reverse();
			held.xok()
		})
	}

	fn actors(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<ThreadActor>> {
		let link = self.link.clone();
		Box::pin(async move {
			let conversation = TwilioLink::conversation_of(&thread)?;
			link.participants(&conversation, page)
				.await?
				.try_map(|person| {
					link.actor(person.author(), ThreadActorKind::User)
				})
		})
	}

	fn open(&self, actor: ActorId) -> Reply<VendorThread> {
		let this = self.clone();
		Box::pin(async move {
			let person = VendorActor::vendor_id(Twilio::ID, &actor)?;
			let proxy = this.proxy_for(&person)?;
			match this.direct_with(&person, proxy.as_deref()).await? {
				Some(thread) => thread.xok(),
				None => this.create_with(&person, proxy.as_deref()).await,
			}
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
			let conversation = TwilioLink::conversation_of(&thread)?;
			let text = TwilioSend::words(&text)?;
			this.check_revisable(&conversation).await?;
			this.link
				.client()
				.post::<Json>(
					"edit message",
					this.message_path(&conversation, post.as_str()),
					&[("Body", &text)],
					Resend::Safe,
				)
				.await?;
			OK
		})
	}

	fn delete(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let conversation = TwilioLink::conversation_of(&thread)?;
			this.check_revisable(&conversation).await?;
			let path = this.message_path(&conversation, post.as_str());
			this.link.client().delete("delete message", path).await
		})
	}
}
