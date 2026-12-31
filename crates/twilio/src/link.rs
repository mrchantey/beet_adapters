//! [`TwilioLink`], what the parts of a [`Twilio`] tag share.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::OnceLock;

/// One tag's client and its props, shared by the handle and the feed.
#[derive(Clone)]
pub(crate) struct TwilioLink {
	client: TwilioClient,
	account: SmolStr,
	pub number: Option<SmolStr>,
	/// Who it posts as.
	pub author: SmolStr,
	/// The service named in the tag.
	service: Option<SmolStr>,
	configuration: Arc<OnceLock<TwilioConfiguration>>,
}

impl TwilioLink {
	/// Who Twilio says posted where nothing does.
	const SYSTEM: &'static str = "system";
	/// The most of any listing in one page.
	const PAGE: usize = 100;

	pub fn new(
		client: TwilioClient,
		account: impl Into<SmolStr>,
		tag: &Twilio,
	) -> Self {
		Self {
			client,
			account: account.into(),
			number: tag.number.clone(),
			author: tag.author.clone().unwrap_or(Self::SYSTEM.into()),
			service: tag.service.clone(),
			configuration: default(),
		}
	}

	pub fn client(&self) -> &TwilioClient { &self.client }
	pub fn describe(&self) -> String { format!("twilio `{}`", self.account) }

	/// Whether `text` is a number as Twilio writes one, by
	/// <https://www.twilio.com/docs/glossary/what-e164>.
	pub fn is_number(text: &str) -> bool {
		text.strip_prefix('+').is_some_and(|digits| {
			(2..=15).contains(&digits.len())
				&& digits.chars().all(|char| char.is_ascii_digit())
		})
	}

	/// The account's configuration, asked for once a run.
	pub async fn configuration(&self) -> Result<TwilioConfiguration> {
		if let Some(held) = self.configuration.get() {
			return held.clone().xok();
		}
		let held = self.client.configuration().await?;
		self.configuration.get_or_init(|| held).clone().xok()
	}

	/// The service its conversations are of, which their files are kept by.
	pub async fn service(&self) -> Result<SmolStr> {
		match &self.service {
			Some(service) => service.clone(),
			None => self.configuration().await?.default_chat_service_sid,
		}
		.xok()
	}

	/// A path within the service.
	pub fn path(&self, segments: &[&str]) -> Url {
		let service = self
			.service
			.iter()
			.fold(Vec::new(), |_, service| vec!["Services", service.as_str()]);
		TwilioClient::path(&[&service, segments].concat())
	}

	// ---- conversations ----

	/// A thread's conversation, by its SID or its unique name.
	pub fn conversation_of(thread: &VendorThreadId) -> Result<SmolStr> {
		match thread.parts().as_slice() {
			[conversation] => conversation.clone().xok(),
			_ => bevybail!("`{thread}` is no conversation of Twilio's"),
		}
	}

	/// "Returns a list of conversations sorted by recent message activity", by
	/// <https://www.twilio.com/docs/conversations-classic/api/conversation-resource#read-multiple-conversation-resources>.
	pub async fn conversations(
		&self,
		size: usize,
		page: Option<PageCursor>,
	) -> Result<Paged<TwilioConversation>> {
		let path = self.path(&["Conversations"]);
		self.client
			.page("list conversations", path, size, page)
			.await
	}

	/// What was said in a conversation, the newest first.
	pub async fn messages(
		&self,
		conversation: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<TwilioMessage>> {
		let path = self
			.path(&["Conversations", conversation, "Messages"])
			.with_param("Order", "desc");
		self.client
			.page("list messages", path, Self::PAGE, page)
			.await
	}

	pub async fn participants(
		&self,
		conversation: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<TwilioParticipant>> {
		let path = self.path(&["Conversations", conversation, "Participants"]);
		self.client
			.page("list participants", path, Self::PAGE, page)
			.await
	}

	/// Everybody in a conversation.
	pub async fn everybody(
		&self,
		conversation: &str,
	) -> Result<Vec<TwilioParticipant>> {
		let mut everybody = Vec::new();
		let mut page = None;
		loop {
			let held = self.participants(conversation, page).await?;
			everybody.extend(held.items);
			page = held.next;
			if page.is_none() {
				return everybody.xok();
			}
		}
	}

	// ---- as the contract has them ----

	/// A conversation as the thread of whoever is in it beside the account.
	pub async fn thread(
		&self,
		conversation: &str,
		name: Option<SmolStr>,
	) -> Result<VendorThread> {
		let others = self
			.everybody(conversation)
			.await?
			.into_iter()
			.filter(|person| person.author() != self.author)
			.map(|person| person.author().to_string())
			.collect::<Vec<_>>();
		VendorThread {
			id: VendorThreadId::from_parts(&[conversation])?,
			name: name
				.filter(|name| !name.is_empty())
				.or_else(|| Some(others.join(", ").into()))
				.filter(|name| !name.is_empty()),
			kind: match others.len() {
				0 | 1 => VendorThreadKind::Direct,
				_ => VendorThreadKind::Group,
			},
		}
		.xok()
	}

	pub fn actor(
		&self,
		author: &str,
		kind: ThreadActorKind,
	) -> Result<ThreadActor> {
		ThreadActor::new_with_id(
			VendorActor::id(Twilio::ID, author)?,
			author,
			match author == self.author {
				true => ThreadActorKind::Agent,
				false => kind,
			},
		)
		.xok()
	}

	pub fn post(&self, message: TwilioMessage) -> Result<VendorPost> {
		let author = message.author.unwrap_or(Self::SYSTEM.into());
		// a program posts as whoever it likes, and is nobody there
		let kind = match message.participant_sid {
			Some(_) => ThreadActorKind::User,
			None => ThreadActorKind::Agent,
		};
		VendorPost {
			id: VendorPostId::parse(&message.sid)?,
			author: self.actor(&author, kind)?,
			text: PostMarkup::plain(message.body.unwrap_or_default().trim())
				.to_markdown(),
			files: message
				.media
				.unwrap_or_default()
				.into_iter()
				.map(|media| VendorFile {
					reference: media.sid,
					name: media.filename,
					media_type: media
						.content_type
						.as_deref()
						.map(MediaType::from),
					size: media.size,
				})
				.collect(),
			sent: message.date_created,
			reply_to: None,
			thread: None,
		}
		.xok()
	}

	/// `post` as the change it lands as, `None` for a program's own.
	///
	/// Whoever is alone with the account speaks to it. Among others it is
	/// spoken to by name, ie `@beet`, so two people are never talked over.
	pub fn change(
		&self,
		thread: &VendorThread,
		post: VendorPost,
	) -> Option<Change> {
		if post.author.kind() == ThreadActorKind::Agent {
			return None;
		}
		let id = post.id.as_str().into();
		let addressed = thread.kind == VendorThreadKind::Direct
			|| post.text.to_lowercase().split_whitespace().any(|word| {
				word.trim_end_matches(|char: char| char.is_ascii_punctuation())
					.strip_prefix('@')
					.is_some_and(|name| name == self.author.to_lowercase())
			});
		PostArrival {
			product: Twilio::ID.into(),
			account: self.account.clone(),
			thread: thread.clone(),
			event: PostEvent::Posted(post),
			addressed,
		}
		.into_change(id)
		.xsome()
	}
}
