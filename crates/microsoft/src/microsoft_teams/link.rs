//! [`TeamsLink`], what the handle and the feed of a tag share.
use super::ids::*;
use super::markup::*;
use super::types::*;
use crate::graph::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::OnceLock;

/// One person's client, and who they are.
#[derive(Clone)]
pub(super) struct TeamsLink {
	pub api: GraphApi,
	account: SmolStr,
	me: Arc<OnceLock<TeamsMe>>,
}

impl TeamsLink {
	/// The most chats or messages a page holds
	/// ([List messages in a chat](https://learn.microsoft.com/en-us/graph/api/chat-list-messages#optional-query-parameters)).
	pub const PAGE: &'static str = "50";

	pub fn new(api: GraphApi, account: impl Into<SmolStr>) -> Self {
		Self {
			api,
			account: account.into(),
			me: default(),
		}
	}

	pub fn account(&self) -> &SmolStr { &self.account }

	/// The person signed in, asked for once a run.
	pub async fn me(&self) -> Result<TeamsMe> {
		if let Some(me) = self.me.get() {
			return me.clone().xok();
		}
		let me = self
			.api
			.read::<TeamsMe>(
				"get user",
				Request::get("me").with_param("$select", "id,displayName"),
			)
			.await?;
		self.me.get_or_init(|| me).clone().xok()
	}

	/// The person signed in is the account, of kind `Agent` as an app is, and
	/// anybody else a user.
	pub fn actor(
		me: &TeamsMe,
		id: &str,
		name: Option<&SmolStr>,
		is_app: bool,
	) -> Result<ThreadActor> {
		ThreadActor::new_with_id(
			TeamsIds::actor(id)?,
			name.map_or(id, SmolStr::as_str),
			match is_app || me.id == id {
				true => ThreadActorKind::Agent,
				false => ThreadActorKind::User,
			},
		)
		.xok()
	}

	/// Everybody in a chat, which is one page
	/// ([List members of a chat](https://learn.microsoft.com/en-us/graph/api/chat-list-members)).
	pub async fn members(&self, chat: &str) -> Result<Vec<TeamsMember>> {
		let path = TeamsPlace::Chat(chat.into()).base().push("members");
		self.api
			.all("list members of a chat", Request::get(path))
			.await
	}

	pub async fn message(
		&self,
		place: &TeamsPlace,
		post: &VendorPostId,
	) -> Result<TeamsMessage> {
		self.api
			.read("get message", Request::get(place.message(post)))
			.await
	}

	/// `message` of `place` as it was said, the mention of the account left
	/// out.
	pub async fn post(
		&self,
		place: &TeamsPlace,
		message: &TeamsMessage,
	) -> Result<VendorPost> {
		let me = self.me().await?;
		// 1. by whom
		let from = message.from.as_ref();
		let Some(who) = from.and_then(TeamsFrom::who) else {
			bevybail!("Teams named nobody as its author");
		};
		let is_app = message.user().is_none();
		let author = Self::actor(
			&me,
			who.id.as_deref().unwrap_or_default(),
			who.display_name.as_ref(),
			is_app,
		)?;
		// 2. its words: a title, the text, then what it passes on
		let mentions = message.mentions.as_deref().unwrap_or_default();
		let read = TeamsMarkup::read(&message.body, mentions, &me.id)?;
		let mut words = message
			.subject
			.iter()
			.filter(|subject| !subject.trim().is_empty())
			.map(|subject| format!("**{}**", subject.trim()))
			.chain([read.markdown])
			.collect::<Vec<_>>();
		for forwarded in message.attached().filter_map(|held| held.forwarded())
		{
			let body = TeamsBody {
				content_type: "html".into(),
				content: Some(forwarded),
			};
			let quoted = TeamsMarkup::read(&body, &[], &me.id)?.markdown;
			words.push(
				quoted
					.lines()
					.map(|line| format!("> {line}"))
					.collect::<Vec<_>>()
					.join("\n"),
			);
		}
		words.retain(|words| !words.is_empty());
		// 3. its files, a picture kept with it and those it links
		let id = TeamsIds::post(&message.id)?;
		let thread = place.thread()?;
		let pictures = read.pictures.iter().map(|picture| VendorFile {
			reference: TeamsFileRef::Hosted {
				thread: thread.clone(),
				post: id.clone(),
				id: picture.clone(),
			}
			.write(),
			name: None,
			media_type: None,
			size: None,
		});
		let files = message.attached().filter_map(|held| {
			let (url, name) = held.file()?;
			VendorFile {
				reference: TeamsFileRef::Shared(url.clone()).write(),
				name: name.cloned(),
				media_type: name
					.map(|name| MediaType::from_path(name.as_str())),
				size: None,
			}
			.xsome()
		});
		VendorPost {
			id: id.clone(),
			author,
			text: words.join("\n\n"),
			files: pictures.chain(files).collect(),
			sent: message.created().unwrap_or(Timestamp::UNIX_EPOCH),
			reply_to: message
				.attached()
				.find_map(|held| held.quoted())
				.map(|quoted| TeamsIds::post(&quoted.message_id))
				.transpose()?,
			// any post of a channel may be answered beneath
			thread: match place {
				TeamsPlace::Channel { beneath: None, .. } => place
					.below(&message.id)
					.map(|below| below.thread())
					.transpose()?,
				TeamsPlace::Channel {
					beneath: Some(parent),
					..
				} if *parent == message.id => Some(thread),
				_ => None,
			},
		}
		.xok()
	}
}

/// Where the bytes of a file are.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum TeamsFileRef {
	/// Kept with a message. Its parts and never the url a message says, which
	/// whoever sent it chose.
	Hosted {
		thread: VendorThreadId,
		post: VendorPostId,
		id: SmolStr,
	},
	/// A link into somebody's OneDrive or a team's SharePoint.
	Shared(SmolStr),
}

impl TeamsFileRef {
	pub fn write(&self) -> SmolStr {
		match self {
			Self::Hosted { thread, post, id } => {
				format!("{thread}/{post}/{id}").into()
			}
			Self::Shared(url) => url.clone(),
		}
	}

	pub fn parse(reference: &str) -> Result<Self> {
		if reference.starts_with("https://") {
			return Self::Shared(reference.into()).xok();
		}
		match reference.split('/').collect::<Vec<_>>().as_slice() {
			[thread, post, id] if !id.is_empty() => Self::Hosted {
				thread: VendorThreadId::parse(thread)?,
				post: VendorPostId::parse(post)?,
				id: (*id).into(),
			}
			.xok(),
			_ => bevybail!("`{reference}` is no file of Teams"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn a_file_is_found_again() {
		for file in [
			TeamsFileRef::Hosted {
				thread: VendorThreadId::from_parts(&["19:a@thread.v2"])
					.unwrap(),
				post: VendorPostId::parse("1").unwrap(),
				id: "aWQ9".into(),
			},
			TeamsFileRef::Shared("https://m365x.sharepoint.com/a.docx".into()),
		] {
			TeamsFileRef::parse(&file.write()).unwrap().xpect_eq(file);
		}
		for stray in ["me/messages", "http://example.com/a", "a/b/"] {
			TeamsFileRef::parse(stray).unwrap_err();
		}
	}
}
