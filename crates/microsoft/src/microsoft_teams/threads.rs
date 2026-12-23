//! [`TeamsThreads`], a person's chats and channels as [`VendorThreads`].
use super::files::*;
use super::ids::*;
use super::link::*;
use super::markup::*;
use super::types::*;
use crate::graph::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The chats a person is in and the channels of their teams, read and written
/// as that person.
#[derive(Clone)]
pub(super) struct TeamsThreads {
	link: TeamsLink,
	files: TeamsFiles,
}

/// One message to be made.
struct TeamsSend {
	written: TeamsWritten,
	/// Each file by its name.
	files: Vec<(String, MediaBytes)>,
}

impl TeamsThreads {
	/// A message is delivered up to 80 KB of its HTML
	/// ([Limits](https://learn.microsoft.com/en-us/microsoftteams/limits-specifications-teams)),
	/// where one character may be escaped as five.
	const LONGEST: usize = 16_000;
	/// The cursor of the page past the last of the chats.
	const CHANNELS: &'static str = "channels";
	/// Where what became of a send would show.
	const LOOK: &'static str = "look in the chat";

	pub fn new(link: TeamsLink) -> Self {
		Self {
			files: TeamsFiles { link: link.clone() },
			link,
		}
	}

	fn limit() -> TextLimit {
		TextLimit {
			bytes: Self::LONGEST,
			..default()
		}
	}

	/// `markdown` as Teams takes it, refused where it is too long.
	fn write(markdown: &str) -> Result<TeamsWritten> {
		match Self::limit().exceeded_by(markdown) {
			Some(found) => Err(VendorThreadError::TooLong {
				limit: Self::limit(),
				found,
			}
			.into()),
			None => TeamsMarkup::write(markdown).xok(),
		}
	}

	/// `posts` as the one message they are.
	fn message(posts: Vec<IntoPost>) -> Result<TeamsSend> {
		let mut words = Vec::new();
		let mut files = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => words.push(text),
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes { bytes, .. } if bytes.is_empty() => {
					bevybail!("Teams takes no empty file")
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
				_ => bevybail!("Teams is sent a text, a url or a file"),
			}
		}
		TeamsSend {
			written: Self::write(&words.join("\n\n"))?,
			files,
		}
		.xok()
	}

	/// The body a message is made with, only what it holds being named.
	fn json(written: TeamsWritten, attached: TeamsAttached) -> Json {
		let mut message = json!({ "body": {
			"contentType": "html",
			"content": format!("{}{}", written.html, attached.html),
		}});
		for (name, held) in [
			("mentions", written.mentions),
			("attachments", attached.attachments),
			("hostedContents", attached.hosted),
		] {
			if !held.is_empty() {
				message[name] = held.into();
			}
		}
		message
	}

	/// The name of `chat`, a chat of two going by the other's and a group
	/// without one by those in it.
	async fn chat(
		&self,
		me: &TeamsMe,
		chat: TeamsChat,
	) -> Result<VendorThread> {
		/// How many are named of a group.
		const NAMED: usize = 3;
		let topic = chat.topic.clone().filter(|topic| !topic.is_empty());
		let name = match topic {
			Some(topic) => Some(topic),
			None => {
				// a page tells of only so many
				let members = match &chat.members {
					Some(members) if members.len() > 1 => members.clone(),
					_ => self.link.members(&chat.id).await?,
				};
				let others = members
					.into_iter()
					.filter(|member| member.user_id.as_ref() != Some(&me.id))
					.filter_map(|member| member.display_name)
					.collect::<Vec<_>>();
				let named = others
					.iter()
					.take(NAMED)
					.map(SmolStr::as_str)
					.collect::<Vec<_>>()
					.join(", ");
				match others.len() {
					0 => None,
					count if count > NAMED => {
						Some(format!("{named} and others").into())
					}
					_ => Some(named.into()),
				}
			}
		};
		VendorThread {
			id: TeamsPlace::Chat(chat.id.clone()).thread()?,
			name,
			kind: chat.kind(),
		}
		.xok()
	}

	/// Every channel of every team the person is in, as `team / channel`.
	async fn channels(&self) -> Result<Vec<VendorThread>> {
		let api = &self.link.api;
		let teams = api
			.all::<TeamsPlaceName>(
				"list joined teams",
				Request::get("me/joinedTeams"),
			)
			.await?;
		let mut threads = Vec::new();
		for team in teams {
			let path =
				Url::coerce("teams").push(team.id.clone()).push("channels");
			let channels = api
				.all::<TeamsPlaceName>(
					"list channels",
					Request::get(path).with_param("$select", "id,displayName"),
				)
				.await?;
			for channel in channels {
				threads.push(VendorThread {
					id: TeamsPlace::Channel {
						team: team.id.clone(),
						channel: channel.id,
						beneath: None,
					}
					.thread()?,
					name: [&team.display_name, &channel.display_name]
						.into_iter()
						.flatten()
						.map(SmolStr::as_str)
						.collect::<Vec<_>>()
						.join(" / ")
						.xmap(SmolStr::from)
						.xsome()
						.filter(|name| !name.is_empty()),
					kind: VendorThreadKind::Channel,
				});
			}
		}
		threads.xok()
	}
}

impl ProductProvider for TeamsThreads {
	fn id(&self) -> &'static str { MicrosoftTeams::ID }
	fn describe(&self) -> String {
		format!("microsoft teams `{}`", self.link.account())
	}
}

impl VendorThreadProvider for TeamsThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			// no page of a send names a key, `client-request-id` only tracing
			// one
			VendorThreadAbility::Keyed => Some(
				"Graph documents no key that has a message made once, and \
				 finding it again by its words would take one said twice for \
				 one lost",
			),
			VendorThreadAbility::ShowTyping => Some(
				"Graph has no call for it: only a bot of the Bot Framework \
				 shows that it is typing",
			),
			_ => None,
		}
	}

	fn text_limit(&self) -> TextLimit { Self::limit() }

	fn me(&self) -> Reply<Actor> {
		let link = self.link.clone();
		Box::pin(async move {
			let me = link.me().await?;
			TeamsLink::actor(&me, &me.id, me.display_name.as_ref(), false)
		})
	}

	/// An answer quotes in a chat, and in a channel is said beneath the post,
	/// going by the ids of both.
	fn send(
		&self,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		reply_to: Option<VendorPostId>,
		_: CallToken,
	) -> Reply<Vec<VendorPostId>> {
		let this = self.clone();
		Box::pin(async move {
			let place = TeamsPlace::parse(&thread)?;
			let TeamsSend { written, files } = Self::message(posts)?;
			let attached = this.files.attach(&place, files).await?;
			let message = Self::json(written, attached);
			// 1. where it goes, a post of a channel being answered beneath it
			let (path, message, parent) = match (&place, reply_to) {
				(TeamsPlace::Chat(_), Some(post)) => (
					place.messages().push("replyWithQuote"),
					json!({
						"messageIds": [post.as_str()],
						"replyMessage": message,
					}),
					None,
				),
				(TeamsPlace::Channel { beneath: None, .. }, Some(post)) => {
					let (parent, _) = post
						.as_str()
						.split_once(':')
						.unwrap_or((post.as_str(), ""));
					let parent = SmolStr::new(parent);
					let below =
						place.below(&parent).map(|below| below.messages());
					(
						below.unwrap_or_else(|| place.messages()),
						message,
						Some(parent),
					)
				}
				// beneath a post every message answers it, and quotes none
				_ => (place.messages(), message, None),
			};
			// 2. sent
			let request = Request::post(path).with_json_body(&message)?;
			let sent = this
				.link
				.api
				.act::<GraphId>("send message", request, Self::LOOK)
				.await?;
			vec![match parent {
				Some(parent) => {
					TeamsIds::post(&format!("{parent}:{}", sent.id))?
				}
				None => TeamsIds::post(&sent.id)?,
			}]
			.xok()
		})
	}

	fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
		let files = self.files.clone();
		Box::pin(async move { files.read(file).await })
	}

	/// The chats, then on a page of their own the channels of every team.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let this = self.clone();
		Box::pin(async move {
			let request = match page.as_ref().map(PageCursor::as_str) {
				Some(Self::CHANNELS) => {
					return this.channels().await?.xmap(Paged::whole).xok();
				}
				Some(link) => GraphApi::follow(link)?,
				None => Request::get("me/chats")
					.with_param("$expand", "members")
					.with_param("$top", TeamsLink::PAGE),
			};
			let held = this
				.link
				.api
				.read::<GraphPage<TeamsChat>>("list chats", request)
				.await?;
			let me = this.link.me().await?;
			let mut items = Vec::with_capacity(held.value.len());
			for chat in held.value {
				items.push(this.chat(&me, chat).await?);
			}
			Paged {
				items,
				next: held
					.next
					.unwrap_or_else(|| Self::CHANNELS.into())
					.xmap(PageCursor::new)
					.xsome(),
			}
			.xok()
		})
	}

	/// A chat by when each was said. A channel is told by when a post or
	/// anything beneath it last changed, so each page is in the order it was
	/// said and one may hold older posts than the next. What is beneath a post
	/// ends with that post, first said.
	fn history(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<VendorPost>> {
		let this = self.clone();
		Box::pin(async move {
			let link = &this.link;
			let place = TeamsPlace::parse(&thread)?;
			let request = match &page {
				Some(page) => GraphApi::follow(page.as_str())?,
				None => {
					let request = Request::get(place.messages())
						.with_param("$top", TeamsLink::PAGE);
					match &place {
						TeamsPlace::Chat(_) => request
							.with_param("$orderby", "createdDateTime desc"),
						TeamsPlace::Channel { .. } => request,
					}
				}
			};
			let mut held = link
				.api
				.read::<GraphPage<TeamsMessage>>("list messages", request)
				.await?;
			if let TeamsPlace::Channel {
				beneath: Some(parent),
				..
			} = &place && held.next.is_none()
			{
				held.value.push(
					link.message(&place, &TeamsIds::post(parent)?).await?,
				);
			}
			held.value.sort_by_key(TeamsMessage::created);
			let mut items = Vec::with_capacity(held.value.len());
			for message in held.value.iter().filter(|message| message.is_said())
			{
				items.push(link.post(&place, message).await?);
			}
			Paged {
				items,
				next: held.next.map(PageCursor::new),
			}
			.xok()
		})
	}

	/// Everybody in the chat or the channel, whoever has spoken beneath a post
	/// of it.
	fn actors(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<Actor>> {
		let this = self.clone();
		Box::pin(async move {
			let place = TeamsPlace::parse(&thread)?;
			let request = match &page {
				Some(page) => GraphApi::follow(page.as_str())?,
				None => Request::get(place.base().push("members")),
			};
			let held = this
				.link
				.api
				.read::<GraphPage<TeamsMember>>("list members", request)
				.await?;
			let me = this.link.me().await?;
			Paged {
				items: held
					.value
					.iter()
					.filter_map(|member| {
						let user = member.user_id.as_ref()?;
						TeamsLink::actor(
							&me,
							user,
							member.display_name.as_ref(),
							false,
						)
						.xsome()
					})
					.collect::<Result<_>>()?,
				next: held.next.map(PageCursor::new),
			}
			.xok()
		})
	}

	/// By [Create chat](https://learn.microsoft.com/en-us/graph/api/chat-post),
	/// which answers the one there is.
	fn open(&self, actor: ActorId) -> Reply<VendorThread> {
		let this = self.clone();
		Box::pin(async move {
			let user = TeamsIds::user(&actor)?;
			let me = this.link.me().await?;
			let members = [&me.id, &user]
				.into_iter()
				.map(|user| {
					json!({
						"@odata.type":
							"#microsoft.graph.aadUserConversationMember",
						"roles": ["owner"],
						"user@odata.bind": format!(
							"{}users({})",
							MicrosoftAccount::GRAPH,
							GraphApi::quoted(user)
						),
					})
				})
				.collect::<Vec<_>>();
			let request = Request::post("chats").with_json_body(&json!({
				"chatType": TeamsChat::DIRECT,
				"members": members,
			}))?;
			let chat = this
				.link
				.api
				.change::<TeamsChat>("create chat", request)
				.await?;
			this.chat(&me, chat).await
		})
	}

	/// What it answered and its files stay as they were.
	fn edit(
		&self,
		thread: VendorThreadId,
		post: VendorPostId,
		text: String,
	) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let place = TeamsPlace::parse(&thread)?;
			let written = Self::write(&text)?;
			let held = this.link.message(&place, &post).await?;
			let quoted = held.attached().find_map(|held| held.quoted());
			let (before, after) = TeamsMarkup::kept(
				&held.body,
				quoted.as_ref().map(|quoted| quoted.message_id.as_str()),
			);
			let request = Request::new(HttpMethod::Patch, place.message(&post))
				.with_json_body(&json!({
					"body": {
						"contentType": "html",
						"content": format!(
							"{before}{}{after}",
							written.html
						),
					},
					"mentions": written.mentions,
					"attachments": held.attachments.unwrap_or_default(),
				}))?;
			this.link.api.ask("update message", request).await?;
			OK
		})
	}

	/// By [chatMessage: softDelete](https://learn.microsoft.com/en-us/graph/api/chatmessage-softdelete),
	/// which only the person who said it may.
	fn delete(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let place = TeamsPlace::parse(&thread)?;
			let path = place.message(&post).push("softDelete");
			let path = match &place {
				TeamsPlace::Chat(_) => {
					let me = this.link.me().await?;
					path.path()
						.iter()
						.cloned()
						.fold(Url::coerce("users").push(me.id), Url::push)
				}
				TeamsPlace::Channel { .. } => path,
			};
			this.link
				.api
				.ask("delete message", Request::post(path))
				.await?;
			OK
		})
	}

	/// A chat is marked read whole, or unread after a time where more was said
	/// past `post`. One read further already is left so.
	fn mark_read(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let TeamsPlace::Chat(id) = TeamsPlace::parse(&thread)? else {
				bevybail!(
					"Graph marks how far a chat is read, and has no call for a \
					 channel"
				);
			};
			let place = TeamsPlace::Chat(id.clone());
			let link = &this.link;
			// 1. how far it is read, and how far it goes
			let chat = link
				.api
				.read::<TeamsChat>(
					"get chat",
					Request::get(place.base())
						.with_param("$expand", "lastMessagePreview"),
				)
				.await?;
			let said = link.message(&place, &post).await?;
			let read = chat.viewpoint.as_ref().and_then(|viewpoint| {
				TeamsMessage::time(&viewpoint.last_message_read_date_time)
			});
			if read >= said.created() && read.is_some() {
				return OK;
			}
			// 2. as whom, by the person's own tenant
			let me = link.me().await?;
			let tenant = link
				.members(&id)
				.await?
				.into_iter()
				.find(|member| member.user_id.as_ref() == Some(&me.id))
				.and_then(|member| member.tenant_id);
			let user = json!({ "id": me.id, "tenantId": tenant });
			let (action, body) = match chat.spoken() > said.created() {
				true => (
					"markChatUnreadForUser",
					json!({
						"user": user,
						"lastMessageReadDateTime": said.created_date_time,
					}),
				),
				false => ("markChatReadForUser", json!({ "user": user })),
			};
			let request = Request::post(place.base().push(action))
				.with_json_body(&body)?;
			link.api.ask("mark chat read", request).await?;
			OK
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The words go once, over the files.
	#[beet::test]
	fn files_share_a_message() {
		let file = || IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: vec![1, 2, 3],
			file_stem: None,
		};
		let send =
			TeamsThreads::message(vec!["**look**".into(), file(), file()])
				.unwrap();
		send.written.html.as_str().xpect_eq("<strong>look</strong>");
		send.files.len().xpect_eq(2);
		send.files[0].0.as_str().xpect_eq("file.png");
		TeamsThreads::message(vec![IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: Vec::new(),
			file_stem: None,
		}])
		.map(drop)
		.unwrap_err();
	}

	/// However it is escaped, the longest text is within what is delivered.
	#[beet::test]
	fn the_longest_text_fits() {
		let html = TeamsThreads::write(&"&".repeat(TeamsThreads::LONGEST))
			.unwrap()
			.html;
		(html.len() <= 80_000).xpect_true();
	}
}
