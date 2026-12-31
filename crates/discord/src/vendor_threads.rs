//! [`DiscordThreads`], a bot's channels as [`VendorThreads`].
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use twilight_model::channel::ChannelType;
use twilight_model::channel::message::Message;
use twilight_model::guild::Guild;
use twilight_model::guild::Member;
use twilight_model::guild::Permissions;
use twilight_model::id::marker::GuildMarker;
use twilight_model::id::marker::RoleMarker;

/// The channels, threads and direct messages one bot reads and writes in.
#[derive(Clone)]
pub(crate) struct DiscordThreads {
	link: DiscordLink,
	/// Where files are, each at an address Discord signed.
	files: ApiClient,
}

impl DiscordThreads {
	/// The most characters of a message, from
	/// <https://docs.discord.com/developers/resources/message#create-message>.
	const LONGEST: usize = 2_000;
	/// The most messages a page holds.
	const PAGE: u16 = 100;
	/// The most members a page holds, of a guild and of a thread.
	const GUILD_PAGE: u16 = 1_000;
	const THREAD_PAGE: u16 = 100;
	/// The largest file a bot sends, from
	/// <https://docs.discord.com/developers/reference#uploading-files>, and the
	/// most bytes one message is sent in, less room for its text.
	const LARGEST_FILE: usize = 20 * 1024 * 1024;
	const LARGEST_SEND: usize = 24 * 1024 * 1024;
	/// The most files of a message, which no page of Discord's documentation
	/// says and its app enforces.
	const MOST_FILES: usize = 10;

	/// <https://docs.discord.com/developers/reference#image-formatting-image-base-url>
	pub fn files_base() -> Result<Url> {
		Url::parse("https://cdn.discordapp.com")
	}

	pub fn new(link: DiscordLink, files: ApiClient) -> Self {
		Self { link, files }
	}

	fn limit() -> TextLimit {
		TextLimit {
			chars: Self::LONGEST,
			..default()
		}
	}

	/// `markdown` as Discord takes it, refused where it is too long.
	fn write(
		markdown: &str,
	) -> Result<(String, twilight_model::channel::message::AllowedMentions)> {
		let (text, allowed) = DiscordMarkup::write(markdown);
		match Self::limit().exceeded_by(&text) {
			Some(found) => Err(VendorThreadError::TooLong {
				limit: Self::limit(),
				found,
			}
			.into()),
			None => (text, allowed).xok(),
		}
	}

	/// The messages `posts` are: one, or several where there are more files
	/// than one holds.
	fn messages(
		channel: Id<ChannelMarker>,
		posts: Vec<IntoPost>,
	) -> Result<Vec<CreateMessage>> {
		// 1. the words together, and the files apart
		let mut words = Vec::new();
		let mut files = Vec::<(String, MediaBytes)>::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => words.push(text),
				IntoPost::Url { url, .. } => words.push(url),
				IntoPost::Bytes {
					media_type,
					bytes,
					file_stem,
				} => {
					if bytes.len() > Self::LARGEST_FILE {
						return Err(VendorThreadError::FileTooLarge {
							limit: Self::LARGEST_FILE,
							found: bytes.len(),
						}
						.into());
					}
					let name =
						VendorFile::name(&media_type, file_stem.as_deref());
					files.push((name, MediaBytes::new(media_type, bytes)));
				}
				_ => bevybail!("Discord is sent a text, a url or a file"),
			}
		}
		let (text, allowed) = Self::write(&words.join("\n\n"))?;
		// 2. the words with the first files
		let empty =
			|| CreateMessage::new(channel).allowed_mentions(allowed.clone());
		let mut messages = Vec::new();
		let mut message = match text.trim().is_empty() {
			true => empty(),
			false => empty().content(text),
		};
		let (mut count, mut size) = (0, 0);
		for (name, file) in files {
			size += file.len();
			if count == Self::MOST_FILES
				|| (count > 0 && size > Self::LARGEST_SEND)
			{
				messages.push(core::mem::replace(&mut message, empty()));
				(count, size) = (0, file.len());
			}
			message = message.file(name, file);
			count += 1;
		}
		messages.push(message);
		messages.xok()
	}

	/// `token` as a nonce: a uuid is 25 digits of base 36, all a nonce holds.
	fn nonce(token: &CallToken) -> String {
		let mut rest = token.vendor_key().as_u128();
		let mut digits = Vec::new();
		while rest > 0 {
			digits
				.push(char::from_digit((rest % 36) as u32, 36).unwrap_or('0'));
			rest /= 36;
		}
		digits.into_iter().rev().collect()
	}

	/// The members of `guild` who can read `channel`, a page of them.
	async fn readers(
		&self,
		guild: Id<GuildMarker>,
		channel: &Channel,
		after: Option<Id<UserMarker>>,
	) -> Result<Paged<ThreadActor>> {
		let http = self.link.http();
		let held = http.send(GetGuild::new(guild)).await?;
		let mut request = GetGuildMembers::new(guild).limit(Self::GUILD_PAGE);
		if let Some(after) = after {
			request = request.after(after);
		}
		let members = http.send(request).await?;
		Paged {
			next: Self::next(
				members.len(),
				Self::GUILD_PAGE,
				members.iter().map(|member| member.user.id).max(),
			),
			items: members
				.iter()
				.filter(|member| Self::can_read(&held, channel, member))
				.map(|member| {
					DiscordLink::actor(&member.user, member.nick.as_deref())
				})
				.collect::<Result<_>>()?,
		}
		.xok()
	}

	/// Whether `member` reads `channel`, computed as
	/// <https://docs.discord.com/developers/topics/permissions#permission-overwrites>
	/// has it. A voice channel's messages take `CONNECT` too, as
	/// <https://docs.discord.com/developers/resources/message#get-channel-messages>
	/// has it.
	fn can_read(guild: &Guild, channel: &Channel, member: &Member) -> bool {
		// 1. what their roles allow in the guild, `@everyone` having its id
		let everyone = guild.id.cast::<RoleMarker>();
		let base = guild
			.roles
			.iter()
			.filter(|role| {
				role.id == everyone || member.roles.contains(&role.id)
			})
			.fold(Permissions::empty(), |all, role| all | role.permissions);
		if guild.owner_id == member.user.id
			|| base.contains(Permissions::ADMINISTRATOR)
		{
			return true;
		}
		// 2. what the channel changes: for everybody, their roles, then them
		let changed = |permissions: Permissions,
		               is_theirs: &dyn Fn(u64) -> bool| {
			let (allow, deny) = channel
				.permission_overwrites
				.iter()
				.flatten()
				.filter(|overwrite| is_theirs(overwrite.id.get()))
				.fold(
					(Permissions::empty(), Permissions::empty()),
					|(allow, deny), overwrite| {
						(allow | overwrite.allow, deny | overwrite.deny)
					},
				);
			(permissions - deny) | allow
		};
		let everybody = changed(base, &|id| id == guild.id.get());
		let by_role = changed(everybody, &|id| {
			member.roles.iter().any(|role| role.get() == id)
		});
		let needed = match channel.kind {
			ChannelType::GuildVoice | ChannelType::GuildStageVoice => {
				Permissions::VIEW_CHANNEL | Permissions::CONNECT
			}
			_ => Permissions::VIEW_CHANNEL,
		};
		changed(by_role, &|id| id == member.user.id.get()).contains(needed)
	}

	/// The people of a thread, a page of them.
	async fn joined(
		&self,
		thread: Id<ChannelMarker>,
		after: Option<Id<UserMarker>>,
	) -> Result<Paged<ThreadActor>> {
		let mut request = GetThreadMembers::new(thread)
			.with_member(true)
			.limit(Self::THREAD_PAGE);
		if let Some(after) = after {
			request = request.after(after);
		}
		let members = self.link.http().send(request).await?;
		Paged {
			next: Self::next(
				members.len(),
				Self::THREAD_PAGE,
				members.iter().filter_map(|member| member.user_id).max(),
			),
			items: members
				.iter()
				.filter_map(|member| member.member.as_ref())
				.map(|member| {
					DiscordLink::actor(&member.user, member.nick.as_deref())
				})
				.collect::<Result<_>>()?,
		}
		.xok()
	}

	/// Where the page after one of `count` begins, none after one not full.
	fn next<T>(
		count: usize,
		limit: u16,
		last: Option<Id<T>>,
	) -> Option<PageCursor> {
		last.filter(|_| count >= limit as usize)
			.map(|last| PageCursor::new(last.to_string()))
	}
}

impl ProductProvider for DiscordThreads {
	fn id(&self) -> &'static str { Discord::ID }
	fn describe(&self) -> String {
		format!("discord `{}`", self.link.account())
	}
}

impl VendorThreadProvider for DiscordThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			// `POST /channels/{id}/messages/{id}/ack` is in no page of the
			// documentation, being the app's own
			VendorThreadAbility::MarkRead => Some(
				"a bot has no read state: the documented api has no route to \
				 acknowledge a message",
			),
			_ => None,
		}
	}

	fn text_limit(&self) -> TextLimit { Self::limit() }

	fn me(&self) -> Reply<ThreadActor> {
		let http = self.link.http().clone();
		Box::pin(async move {
			let me = http.send(GetCurrentUser).await?;
			ThreadActor::new_with_id(
				DiscordIds::actor(me.id)?,
				me.global_name.as_deref().unwrap_or(&me.name),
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
			let channel = DiscordIds::channel(&thread)?;
			let mut reply_to =
				reply_to.as_ref().map(DiscordIds::message).transpose()?;
			let mut sent = Vec::new();
			let messages = Self::messages(channel, posts)?;
			for (index, message) in messages.into_iter().enumerate() {
				let token = match index {
					0 => token.clone(),
					index => token.part(index),
				};
				let mut message = message.nonce(Self::nonce(&token));
				if let Some(post) = reply_to.take() {
					message = message.reply_to(post);
				}
				match this.link.http().send(message).await {
					Ok(message) => sent.push(DiscordIds::post(message.id)?),
					Err(err) if sent.is_empty() => return Err(err),
					Err(err) => {
						warn!("a part of a send to {thread} failed: {err}");
						return Err(
							VendorThreadError::partly_sent(sent, &err).into()
						);
					}
				}
			}
			sent.xok()
		})
	}

	/// The address of a file lapses within a day, so it is asked for with its
	/// message each time.
	fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move {
			// 1. where it is now
			let reference = file.reference.as_str();
			let [channel, message, id] =
				reference.split('/').collect::<Vec<_>>()[..]
			else {
				bevybail!("`{reference}` is no file of Discord's");
			};
			let message = this
				.link
				.http()
				.send(GetMessage::new(
					DiscordIds::parse(channel)?,
					DiscordIds::parse(message)?,
				))
				.await?;
			let Some(attachment) = message
				.attachments
				.into_iter()
				.find(|attachment| attachment.id.to_string() == id)
			else {
				return Err(ApiError {
					product: Discord::ID.into(),
					action: "read file".into(),
					failure: ApiFailure::new(
						ApiFailureKind::NotFound,
						"its message no longer holds the file",
					),
				}
				.into());
			};
			// 2. its bytes, asked for nowhere but where Discord keeps them
			let base = Self::files_base()?.to_string();
			let base = base.trim_end_matches('/');
			let Some(path) = attachment
				.url
				.strip_prefix(base)
				.and_then(|path| path.strip_prefix('/'))
			else {
				bevybail!("Discord keeps the file somewhere other than {base}");
			};
			let response = this
				.files
				.send("read file", Request::get(path), Resend::Safe)
				.await?;
			let media_type = attachment
				.content_type
				.as_deref()
				.map(MediaType::from)
				.unwrap_or_else(|| MediaType::from_path(&attachment.filename));
			MediaBytes::new(media_type, response.body).xok()
		})
	}

	/// The channels of a guild at a time, the direct ones this run has seen
	/// before them.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let this = self.clone();
		Box::pin(async move {
			// 1. the direct ones, which Discord does not list
			let mut threads = match page {
				Some(_) => Vec::new(),
				None => this
					.link
					.directs()
					.iter()
					.map(DiscordLink::thread)
					.collect::<Result<Vec<_>>>()?,
			};
			// 2. the next guild
			let http = this.link.http();
			let mut request = GetCurrentUserGuilds::new().limit(1);
			if let Some(page) = page {
				request = request.after(DiscordIds::parse(page.as_str())?);
			}
			let Some(guild) = http.send(request).await?.into_iter().next()
			else {
				return Paged::whole(threads).xok();
			};
			// 3. its channels
			let channels = http.send(GetGuildChannels::new(guild.id)).await?;
			for channel in &channels {
				if DiscordLink::is_written_in(channel.kind) {
					threads.push(DiscordLink::thread(channel)?);
				}
			}
			this.link.remember(Some(guild.id), channels);
			Paged {
				items: threads,
				next: PageCursor::new(guild.id.to_string()).xsome(),
			}
			.xok()
		})
	}

	fn history(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<VendorPost>> {
		let this = self.clone();
		Box::pin(async move {
			let mut request =
				GetChannelMessages::new(DiscordIds::channel(&thread)?)
					.limit(Self::PAGE);
			if let Some(page) = page {
				request = request.before(DiscordIds::parse(page.as_str())?);
			}
			let messages: Vec<Message> = this.link.http().send(request).await?;
			let me = this.link.me().await?;
			Paged {
				next: Self::next(
					messages.len(),
					Self::PAGE,
					messages.last().map(|message| message.id),
				),
				// told newest first
				items: messages
					.iter()
					.rev()
					.filter(|message| DiscordLink::is_said(message))
					.map(|message| this.link.post(message, &me))
					.collect::<Result<_>>()?,
			}
			.xok()
		})
	}

	fn actors(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<ThreadActor>> {
		let this = self.clone();
		Box::pin(async move {
			let id = DiscordIds::channel(&thread)?;
			let after = page
				.map(|page| DiscordIds::parse(page.as_str()))
				.transpose()?;
			// asked again, since its permissions change
			let channel = this.link.http().send(GetChannel::new(id)).await?;
			match (channel.kind, channel.guild_id) {
				(
					ChannelType::PublicThread
					| ChannelType::PrivateThread
					| ChannelType::AnnouncementThread,
					_,
				) => this.joined(id, after).await,
				(_, Some(guild)) => this.readers(guild, &channel, after).await,
				(_, None) => channel
					.recipients
					.iter()
					.flatten()
					.map(|user| DiscordLink::actor(user, None))
					.collect::<Result<Vec<_>>>()?
					.xmap(Paged::whole)
					.xok(),
			}
		})
	}

	fn open(&self, actor: ActorId) -> Reply<VendorThread> {
		let this = self.clone();
		Box::pin(async move {
			let request = CreatePrivateChannel::new(DiscordIds::user(&actor)?);
			let channel = this.link.http().send(request).await?;
			let thread = DiscordLink::thread(&channel)?;
			this.link.remember(None, [channel]);
			thread.xok()
		})
	}

	fn edit(
		&self,
		thread: VendorThreadId,
		post: VendorPostId,
		text: String,
	) -> Reply {
		let http = self.link.http().clone();
		Box::pin(async move {
			let (text, allowed) = Self::write(&text)?;
			http.send(
				EditMessage::new(
					DiscordIds::channel(&thread)?,
					DiscordIds::message(&post)?,
				)
				.content(text)
				.allowed_mentions(allowed),
			)
			.await?;
			OK
		})
	}

	fn delete(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let http = self.link.http().clone();
		Box::pin(async move {
			http.send(DeleteMessage::new(
				DiscordIds::channel(&thread)?,
				DiscordIds::message(&post)?,
			))
			.await
		})
	}

	/// For ten seconds, or until it sends, as
	/// <https://docs.discord.com/developers/resources/channel#trigger-typing-indicator>
	/// has it.
	fn show_typing(&self, thread: VendorThreadId) -> Reply {
		let http = self.link.http().clone();
		Box::pin(async move {
			http.send(CreateTypingTrigger::new(DiscordIds::channel(&thread)?))
				.await
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use crate::mock::DiscordMock;

	/// Twenty two characters or so, each token its own.
	#[beet::test]
	fn a_nonce_fits() {
		let token = CallToken::new("ffffffff-ffff-ffff-ffff-ffffffffffff");
		let nonce = DiscordThreads::nonce(&token);
		(nonce.len() <= CreateMessage::MAX_NONCE).xpect_true();
		(nonce != DiscordThreads::nonce(&token.part(1))).xpect_true();
	}

	/// Seeing a voice channel is not reading it.
	#[beet::test]
	fn a_voice_channel_takes_connect_to_read() {
		let guild = serde_json::from_value::<Guild>(DiscordMock::guild(
			DiscordMock::GUILD,
		))
		.unwrap();
		let member = serde_json::from_value::<Member>(serde_json::json!({
			"user": DiscordMock::user(DiscordMock::BILLY),
			"roles": [],
			"joined_at": "2015-04-26T06:26:56.936000+00:00",
			"deaf": false,
			"mute": false,
			"flags": 0,
		}))
		.unwrap();
		let reads = |kind: u8| {
			let channel = serde_json::from_value::<Channel>(
				serde_json::json!({ "id": "2006", "type": kind }),
			)
			.unwrap();
			DiscordThreads::can_read(&guild, &channel, &member)
		};
		reads(0).xpect_true();
		reads(2).xpect_false();
	}

	/// The words go once, with the first files, and nothing is over ten.
	#[beet::test]
	fn many_files_are_several_messages() {
		let file = || IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: vec![1, 2, 3],
			file_stem: None,
		};
		let posts = core::iter::once(IntoPost::from("look"))
			.chain((0..12).map(|_| file()))
			.collect();
		let messages = DiscordThreads::messages(Id::new(1), posts).unwrap();
		messages.len().xpect_eq(2);
		messages[0].content.as_deref().xpect_eq(Some("look"));
		messages[1].content.xpect_none();
	}
}
