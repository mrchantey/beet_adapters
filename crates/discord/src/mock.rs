//! [`DiscordMock`], Discord written from its documentation, and the suites run
//! against it.
//!
//! Each reply cites its page. What no page says is marked `assumed`.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// Two guilds a bot is in and one whose channels it cannot write in, held in
/// memory.
#[derive(Clone)]
pub(crate) struct DiscordMock(Arc<Mutex<State>>);

struct State {
	channels: Vec<Json>,
	/// Every message, oldest first.
	messages: Vec<Json>,
	/// The bytes of each file by the path it is kept at.
	files: BTreeMap<String, Vec<u8>>,
	/// The message made under each nonce.
	nonces: BTreeMap<String, u64>,
	/// How many messages were ever made, each a second after the last.
	made: u64,
	/// What interactions were answered with.
	answers: Vec<Json>,
}

impl DiscordMock {
	pub const BOT: u64 = 42;
	pub const APPLICATION: u64 = 7;
	pub const GUILD: u64 = 3001;
	/// One holding a category alone, so its page of channels is empty.
	const BARE_GUILD: u64 = 3002;
	const OTHER_GUILD: u64 = 3003;
	pub const GENERAL: u64 = 2001;
	const NEWS: u64 = 2002;
	const CATEGORY: u64 = 2003;
	const LOBBY: u64 = 2005;
	pub const SUBTHREAD: u64 = 2010;
	/// A person of the guild, and one more in none of its channels.
	pub const BILLY: u64 = 4004;
	const ROBIN: u64 = 4005;
	/// A role that may not see `#general`.
	const MUTED: u64 = 5001;

	/// The id of the message made `index` seconds in, holding its time as
	/// <https://docs.discord.com/developers/reference#snowflakes> has it.
	pub fn message_id(index: u64) -> u64 {
		DiscordIds::at(Timestamp::from_secs(1_600_000_000 + index as i64))
	}

	fn state(&self) -> MutexGuard<'_, State> { self.0.lock().unwrap() }

	/// What the bot sent, its files left out.
	pub fn sent(&self) -> Vec<Json> {
		self.state()
			.messages
			.iter()
			.filter(|message| message["author"]["id"] == Self::BOT.to_string())
			.cloned()
			.collect()
	}

	/// What the bot answered interactions with, in order.
	pub fn answers(&self) -> Vec<Json> { self.state().answers.clone() }

	pub fn ids() -> VendorThreadMockIds {
		let thread = |id: u64| VendorThreadId::parse(&id.to_string()).unwrap();
		let actor =
			|id: u64| VendorActor::id("discord", &id.to_string()).unwrap();
		let post = |index: u64| {
			VendorPostId::parse(&Self::message_id(index).to_string()).unwrap()
		};
		VendorThreadMockIds {
			thread: thread(Self::GENERAL),
			posts: (1..=30).chain(131..=230).map(post).collect(),
			file: Some((post(2), b"\x89PNG\r\n\x1a\nmock".to_vec())),
			threads: [Self::GENERAL, Self::NEWS, Self::LOBBY]
				.map(thread)
				.to_vec(),
			actors: vec![actor(Self::BOT), actor(Self::BILLY)],
			person: actor(Self::BILLY),
		}
	}

	// ---- the objects ----

	/// <https://docs.discord.com/developers/resources/user#user-object>
	pub fn user(id: u64) -> Json {
		let name = match id {
			Self::BOT => "beetbot",
			Self::BILLY => "billy",
			_ => "robin",
		};
		json!({
			"id": id.to_string(),
			"username": name,
			"discriminator": "0",
			"global_name": null,
			"avatar": null,
			"bot": id == Self::BOT,
			"mfa_enabled": false,
			"public_flags": 0,
		})
	}

	/// <https://docs.discord.com/developers/resources/guild#guild-member-object>
	fn member(id: u64) -> Json {
		let roles = match id {
			Self::ROBIN => vec![Self::MUTED.to_string()],
			_ => Vec::new(),
		};
		json!({
			"user": Self::user(id),
			"nick": null,
			"avatar": null,
			"roles": roles,
			"joined_at": "2015-04-26T06:26:56.936000+00:00",
			"deaf": false,
			"mute": false,
			"flags": 0,
			"communication_disabled_until": null,
		})
	}

	/// <https://docs.discord.com/developers/topics/permissions#role-object>
	fn role(id: u64, permissions: u64) -> Json {
		json!({
			"id": id.to_string(),
			"name": "a role",
			"color": 0,
			"colors": {
				"primary_color": 0,
				"secondary_color": null,
				"tertiary_color": null,
			},
			"hoist": false,
			"icon": null,
			"unicode_emoji": null,
			"position": 0,
			"permissions": permissions.to_string(),
			"managed": false,
			"mentionable": false,
			"flags": 0,
		})
	}

	/// <https://docs.discord.com/developers/resources/guild#guild-object>
	pub fn guild(id: u64) -> Json {
		// `VIEW_CHANNEL` and `SEND_MESSAGES`
		let everyone = Self::role(id, (1 << 10) | (1 << 11));
		json!({
			"id": id.to_string(),
			"name": "Beetmania",
			"icon": null,
			"description": null,
			"splash": null,
			"discovery_splash": null,
			"features": [],
			"emojis": [],
			"stickers": [],
			"banner": null,
			// somebody who is not in the pages of members
			"owner_id": "4000",
			"application_id": null,
			"afk_channel_id": null,
			"afk_timeout": 300,
			"system_channel_id": null,
			"verification_level": 0,
			"roles": [everyone, Self::role(Self::MUTED, 0)],
			"default_message_notifications": 1,
			"mfa_level": 0,
			"explicit_content_filter": 0,
			"vanity_url_code": null,
			"premium_tier": 0,
			"system_channel_flags": 0,
			"preferred_locale": "en-US",
			"rules_channel_id": null,
			"public_updates_channel_id": null,
			"safety_alerts_channel_id": null,
			"nsfw_level": 0,
			"premium_progress_bar_enabled": false,
			"approximate_member_count": 3,
		})
	}

	/// <https://docs.discord.com/developers/resources/channel#channel-object>
	fn channel(id: u64, kind: u8, guild: u64, name: &str) -> Json {
		json!({
			"id": id.to_string(),
			"type": kind,
			"guild_id": guild.to_string(),
			"name": name,
			"position": 0,
			"permission_overwrites": [],
			"nsfw": false,
			"parent_id": null,
			"last_message_id": null,
		})
	}

	/// <https://docs.discord.com/developers/resources/message#message-object>
	pub fn message(id: u64, channel: u64, author: u64, content: &str) -> Json {
		let sent =
			Timestamp::from_millis((id >> 22) as i64 + 1_420_070_400_000)
				.format_iso8601();
		// each mention is listed too, with its user
		let mentions = [Self::BOT, Self::BILLY, Self::ROBIN]
			.into_iter()
			.filter(|user| content.contains(&format!("<@{user}>")))
			.map(Self::user)
			.collect::<Vec<_>>();
		json!({
			"id": id.to_string(),
			"channel_id": channel.to_string(),
			"author": Self::user(author),
			"content": content,
			"timestamp": sent.replace('Z', "000+00:00"),
			"edited_timestamp": null,
			"tts": false,
			"mention_everyone": false,
			"mentions": mentions,
			"mention_roles": [],
			"attachments": [],
			"embeds": [],
			"pinned": false,
			"type": 0,
		})
	}

	// ---- the replies ----

	/// <https://docs.discord.com/developers/reference#error-messages>, with a
	/// code of
	/// <https://docs.discord.com/developers/topics/opcodes-and-status-codes#json>.
	fn error(status: StatusCode, code: u64, message: &str) -> Response {
		Response::with_json(&json!({ "message": message, "code": code }))
			.unwrap()
			.with_status(status)
	}

	fn unknown_channel() -> Result<Response> {
		Self::error(StatusCode::NOT_FOUND, 10_003, "Unknown Channel").xok()
	}
	fn unknown_message() -> Result<Response> {
		Self::error(StatusCode::NOT_FOUND, 10_008, "Unknown Message").xok()
	}

	fn no_content() -> Result<Response> {
		Response::from_status(StatusCode::NO_CONTENT).xok()
	}

	fn number(parts: &RequestParts, name: &str) -> Option<u64> {
		parts.get_param(name).and_then(|value| value.parse().ok())
	}

	/// The items after `after` in the order of their ids, `limit` of them, as
	/// the guilds, the members and a thread's members are paged.
	fn after(parts: &RequestParts, ids: &[u64], limit: u64) -> Vec<u64> {
		let after = Self::number(parts, "after").unwrap_or_default();
		let limit = Self::number(parts, "limit").unwrap_or(limit);
		ids.iter()
			.filter(|id| **id > after)
			.take(limit as usize)
			.copied()
			.collect()
	}

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Result<Response> {
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let authorization = parts.headers.first_raw("authorization");
		if parts.url().host() == Some("cdn.discordapp.com") {
			return self.file(&path, authorization);
		}
		let ["api", "v10", path @ ..] = path.as_slice() else {
			return Self::error(StatusCode::NOT_FOUND, 0, "404: Not Found")
				.xok();
		};
		// the callback and followups of an interaction want no token, its own
		// being in the path
		let is_open = matches!(path[0], "interactions" | "webhooks");
		if !is_open && !authorization.is_some_and(|key| key.starts_with("Bot "))
		{
			return Self::error(
				StatusCode::UNAUTHORIZED,
				0,
				"401: Unauthorized",
			)
			.xok();
		}
		match (*parts.method(), path) {
			// https://docs.discord.com/developers/resources/user
			(HttpMethod::Get, ["users", "@me"]) => {
				Response::with_json(&Self::user(Self::BOT))
			}
			(HttpMethod::Get, ["users", "@me", "guilds"]) => {
				let ids = [Self::GUILD, Self::BARE_GUILD, Self::OTHER_GUILD];
				let guilds = Self::after(parts, &ids, 200)
					.into_iter()
					.map(|id| {
						json!({
							"id": id.to_string(),
							"name": "Beetmania",
							"icon": null,
							"banner": null,
							"owner": false,
							"permissions": "3072",
							"features": [],
						})
					})
					.collect::<Vec<_>>();
				Response::with_json(&guilds)
			}
			(HttpMethod::Post, ["users", "@me", "channels"]) => {
				self.open(serde_json::from_slice(body)?)
			}
			// https://docs.discord.com/developers/resources/guild
			(HttpMethod::Get, ["guilds", guild, rest @ ..]) => {
				self.in_guild(parts, guild.parse()?, rest)
			}
			// https://docs.discord.com/developers/resources/channel
			(method, ["channels", channel, rest @ ..]) => {
				self.in_channel(method, parts, channel.parse()?, rest, body)
			}
			// https://docs.discord.com/developers/interactions/application-commands#bulk-overwrite-global-application-commands
			(HttpMethod::Put, ["applications", _, "commands"]) => {
				Self::overwrite(serde_json::from_slice(body)?)
			}
			// https://docs.discord.com/developers/interactions/receiving-and-responding
			(HttpMethod::Post, ["interactions", _, _, "callback"]) => {
				let answer = serde_json::from_slice(body)?;
				self.state().answers.push(answer);
				Self::no_content()
			}
			(
				HttpMethod::Patch,
				["webhooks", _, _, "messages", "@original"],
			)
			| (HttpMethod::Post, ["webhooks", _, _]) => {
				let answer = serde_json::from_slice::<Json>(body)?;
				self.state().answers.push(answer.clone());
				let content = answer["content"].as_str().unwrap_or_default();
				Response::with_json(&Self::message(
					Self::message_id(1),
					Self::GENERAL,
					Self::BOT,
					content,
				))
			}
			_ => Self::error(StatusCode::NOT_FOUND, 0, "404: Not Found").xok(),
		}
	}

	/// Refused past the limits of
	/// <https://docs.discord.com/developers/interactions/application-commands#registering-a-command>,
	/// 100 commands of 25 options each, and where "required `options`" are not
	/// "listed before optional options".
	fn overwrite(commands: Json) -> Result<Response> {
		let commands =
			commands.as_array().map(Vec::as_slice).unwrap_or_default();
		let is_refused = commands.len() > 100
			|| commands.iter().any(|command| {
				let options = command["options"]
					.as_array()
					.map(Vec::as_slice)
					.unwrap_or_default();
				options.len() > 25
					|| options.windows(2).any(|pair| {
						pair[0]["required"] != true
							&& pair[1]["required"] == true
					})
			});
		match is_refused {
			true => Self::error(
				StatusCode::BAD_REQUEST,
				50_035,
				"Invalid Form Body",
			)
			.xok(),
			false => Response::with_json(&commands),
		}
	}

	/// The bytes of an attachment, at the address signed as
	/// <https://docs.discord.com/developers/reference#signed-attachment-cdn-urls>
	/// has it. Assumed: that one asked for with a token is as good, so it is
	/// refused here, a token having no business there.
	fn file(
		&self,
		path: &[&str],
		authorization: Option<&str>,
	) -> Result<Response> {
		if authorization.is_some() {
			return Response::from_status(StatusCode::BAD_REQUEST).xok();
		}
		match self.state().files.get(&path.join("/")) {
			Some(bytes) => Response::ok().with_body(bytes.clone()).xok(),
			None => Response::not_found().xok(),
		}
	}

	/// <https://docs.discord.com/developers/resources/user#create-dm>, "if one
	/// already exists, it will be returned instead".
	fn open(&self, body: Json) -> Result<Response> {
		let person = body["recipient_id"]
			.as_str()
			.and_then(|id| id.parse::<u64>().ok())
			.ok_or_else(|| bevyhow!("no recipient"))?;
		let id = 9_000 + person;
		let mut state = self.state();
		if let Some(channel) = state.find(id) {
			return Response::with_json(channel);
		}
		let channel = json!({
			"id": id.to_string(),
			"type": 1,
			"last_message_id": null,
			"recipients": [Self::user(person)],
		});
		state.channels.push(channel.clone());
		Response::with_json(&channel)
	}

	fn in_guild(
		&self,
		parts: &RequestParts,
		guild: u64,
		path: &[&str],
	) -> Result<Response> {
		let is_of = |channel: &&Json| channel["guild_id"] == guild.to_string();
		let is_thread =
			|channel: &&Json| matches!(channel["type"].as_u64(), Some(10..=12));
		let state = self.state();
		match path {
			[] => Response::with_json(&Self::guild(guild)),
			// "does not include threads"
			["channels"] => Response::with_json(
				&state
					.channels
					.iter()
					.filter(is_of)
					.filter(|channel| !is_thread(channel))
					.collect::<Vec<_>>(),
			),
			// "threads are ordered by their id, in descending order"
			["threads", "active"] => Response::with_json(&json!({
				"threads": state
					.channels
					.iter()
					.filter(is_of)
					.filter(is_thread)
					.collect::<Vec<_>>(),
				"members": [],
			})),
			["members"] => {
				let ids = [Self::BOT, Self::BILLY, Self::ROBIN];
				Response::with_json(
					&Self::after(parts, &ids, 1)
						.into_iter()
						.map(Self::member)
						.collect::<Vec<_>>(),
				)
			}
			_ => Self::error(StatusCode::NOT_FOUND, 0, "404: Not Found").xok(),
		}
	}

	fn in_channel(
		&self,
		method: HttpMethod,
		parts: &RequestParts,
		channel: u64,
		path: &[&str],
		body: &[u8],
	) -> Result<Response> {
		let mut state = self.state();
		let Some(held) = state.find(channel).cloned() else {
			return Self::unknown_channel();
		};
		match (method, path) {
			(HttpMethod::Get, []) => Response::with_json(&held),
			// https://docs.discord.com/developers/resources/channel#trigger-typing-indicator
			(HttpMethod::Post, ["typing"]) => Self::no_content(),
			// https://docs.discord.com/developers/resources/channel#list-thread-members
			(HttpMethod::Get, ["thread-members"]) => {
				let ids = [Self::BOT, Self::BILLY];
				Response::with_json(
					&Self::after(parts, &ids, 100)
						.into_iter()
						.map(|id| {
							json!({
								"id": channel.to_string(),
								"user_id": id.to_string(),
								"join_timestamp": "2021-04-12T23:40:39.855793+00:00",
								"flags": 0,
								"member": Self::member(id),
							})
						})
						.collect::<Vec<_>>(),
				)
			}
			(HttpMethod::Get, ["messages"]) => {
				Response::with_json(&state.page(parts, channel))
			}
			(HttpMethod::Post, ["messages"]) => {
				state.create(channel, parts, body)
			}
			(method, ["messages", id]) => {
				let Some(index) = state.messages.iter().position(|message| {
					message["id"] == *id
						&& message["channel_id"] == channel.to_string()
				}) else {
					return Self::unknown_message();
				};
				match method {
					// https://docs.discord.com/developers/resources/message#delete-message
					HttpMethod::Delete => {
						state.messages.remove(index);
						Self::no_content()
					}
					// https://docs.discord.com/developers/resources/message#edit-message
					HttpMethod::Patch => {
						let message = &mut state.messages[index];
						if message["author"]["id"] != Self::BOT.to_string() {
							return Self::error(
								StatusCode::FORBIDDEN,
								50_005,
								"Cannot edit a message authored by another user",
							)
							.xok();
						}
						let edit = serde_json::from_slice::<Json>(body)?;
						message["content"] = edit["content"].clone();
						message["edited_timestamp"] =
							json!("2026-01-01T00:00:00.000000+00:00");
						Response::with_json(message)
					}
					_ => Response::with_json(&state.messages[index]),
				}
			}
			_ => Self::error(StatusCode::NOT_FOUND, 0, "404: Not Found").xok(),
		}
	}
}

impl State {
	fn find(&self, channel: u64) -> Option<&Json> {
		self.channels
			.iter()
			.find(|held| held["id"] == channel.to_string())
	}

	/// <https://docs.discord.com/developers/resources/message#get-channel-messages>,
	/// "in descending order" and 50 unless it is said. Assumed: that `after`
	/// answers those nearest to it, as `before` does.
	fn page(&self, parts: &RequestParts, channel: u64) -> Vec<Json> {
		let number = |name| DiscordMock::number(parts, name);
		let limit = number("limit").unwrap_or(50) as usize;
		let id = |message: &Json| {
			message["id"].as_str().unwrap().parse::<u64>().unwrap()
		};
		let held = self
			.messages
			.iter()
			.filter(|message| message["channel_id"] == channel.to_string());
		let mut page = match (number("after"), number("before")) {
			(Some(after), _) => held
				.filter(|message| id(message) > after)
				.take(limit)
				.cloned()
				.collect::<Vec<_>>(),
			(None, before) => {
				let mut newest = held
					.rev()
					.filter(|message| {
						before.is_none_or(|before| id(message) < before)
					})
					.take(limit)
					.cloned()
					.collect::<Vec<_>>();
				newest.reverse();
				newest
			}
		};
		page.reverse();
		page
	}

	/// Say `content` in `channel`, answering its id.
	fn say(&mut self, channel: u64, author: u64, content: &str) -> u64 {
		self.made += 1;
		let id = DiscordMock::message_id(self.made);
		self.messages
			.push(DiscordMock::message(id, channel, author, content));
		let held = self
			.channels
			.iter_mut()
			.find(|held| held["id"] == channel.to_string());
		if let Some(held) = held {
			held["last_message_id"] = json!(id.to_string());
		}
		id
	}

	/// <https://docs.discord.com/developers/resources/message#create-message>
	fn create(
		&mut self,
		channel: u64,
		parts: &RequestParts,
		body: &[u8],
	) -> Result<Response> {
		// 1. a body, or a form of one and its files
		let content_type =
			parts.headers.first_raw("content-type").unwrap_or_default();
		let (body, files) = match content_type.starts_with("multipart/") {
			false => (serde_json::from_slice::<Json>(body)?, Vec::new()),
			true => {
				let form = Multipart::parse(content_type, body)?;
				let (payload, files): (Vec<_>, Vec<_>) = form
					.into_parts()
					.into_iter()
					.partition(|part| part.name() == Some("payload_json"));
				let payload = payload
					.first()
					.ok_or_else(|| bevyhow!("a form without its payload"))?;
				(serde_json::from_slice(payload.media().bytes())?, files)
			}
		};
		// 2. what it refuses
		let content = body["content"].as_str().unwrap_or_default();
		if content.is_empty() && files.is_empty() {
			return DiscordMock::error(
				StatusCode::BAD_REQUEST,
				50_006,
				"Cannot send an empty message",
			)
			.xok();
		}
		let nonce = body["nonce"].as_str().map(str::to_string);
		if content.chars().count() > 2_000
			|| nonce.as_ref().is_some_and(|nonce| nonce.len() > 25)
		{
			return DiscordMock::error(
				StatusCode::BAD_REQUEST,
				50_035,
				"Invalid Form Body",
			)
			.xok();
		}
		// 3. "if another message was created by the same author with the same
		// nonce, that message will be returned"
		let is_enforced = body["enforce_nonce"] == true;
		if let Some(nonce) = nonce.as_ref().filter(|_| is_enforced)
			&& let Some(id) = self.nonces.get(nonce)
		{
			let id = id.to_string();
			return Response::with_json(
				&self.messages.iter().find(|message| message["id"] == id),
			);
		}
		// 4. the message
		let id = self.say(channel, DiscordMock::BOT, content);
		if let Some(nonce) = nonce {
			self.nonces.insert(nonce, id);
		}
		let attachments = files
			.iter()
			.enumerate()
			.map(|(index, file)| {
				self.keep(
					channel,
					id + 1 + index as u64,
					file.filename().unwrap_or("unknown"),
					file.media().bytes(),
				)
			})
			.collect::<Vec<_>>();
		let replied = body["message_reference"]["message_id"]
			.as_str()
			.map(str::to_string);
		let message = self.messages.last_mut().unwrap();
		message["attachments"] = attachments.into();
		if let Some(replied) = replied {
			message["type"] = json!(19);
			message["message_reference"] = json!({
				"type": 0,
				"channel_id": channel.to_string(),
				"message_id": replied,
			});
		}
		Response::with_json(message)
	}

	/// <https://docs.discord.com/developers/resources/message#attachment-object>
	fn keep(
		&mut self,
		channel: u64,
		id: u64,
		name: &str,
		bytes: &[u8],
	) -> Json {
		let path = format!("attachments/{channel}/{id}/{name}");
		self.files.insert(path.clone(), bytes.to_vec());
		json!({
			"id": id.to_string(),
			"filename": name,
			"content_type": MediaType::from_path(name).to_string(),
			"size": bytes.len(),
			"url": format!(
				"https://cdn.discordapp.com/{path}?ex=65d903de&is=65c68ede&hm=2481f30d"
			),
			"proxy_url": format!("https://media.discordapp.net/{path}"),
		})
	}
}

impl Default for DiscordMock {
	fn default() -> Self {
		let mut general =
			Self::channel(Self::GENERAL, 0, Self::GUILD, "general");
		// the role that may not see it
		general["permission_overwrites"] = json!([{
			"id": Self::MUTED.to_string(),
			"type": 0,
			"allow": "0",
			"deny": "1024",
		}]);
		let mut subthread =
			Self::channel(Self::SUBTHREAD, 11, Self::GUILD, "a question");
		subthread["parent_id"] = json!(Self::GENERAL.to_string());
		let mut state = State {
			channels: vec![
				general,
				Self::channel(Self::NEWS, 5, Self::GUILD, "news"),
				Self::channel(Self::CATEGORY, 4, Self::BARE_GUILD, "Talk"),
				Self::channel(Self::LOBBY, 0, Self::OTHER_GUILD, "lobby"),
				subthread,
			],
			messages: Vec::new(),
			files: default(),
			nonces: default(),
			made: 0,
			answers: Vec::new(),
		};
		for index in 1..=230 {
			state.say(Self::GENERAL, Self::BILLY, &format!("said {index}"));
			// a hundred who joined, `USER_JOIN` having no words
			if (31..=130).contains(&index) {
				let message = state.messages.last_mut().unwrap();
				message["type"] = json!(7);
				message["content"] = json!("");
			}
		}
		let file = state.keep(
			Self::GENERAL,
			8_001,
			"cat.png",
			b"\x89PNG\r\n\x1a\nmock",
		);
		state.messages[1]["attachments"] = json!([file]);
		Self(Arc::new(Mutex::new(state)))
	}
}

impl VendorMock for DiscordMock {
	fn install(&self, app: &mut App) { app.add_plugins(DiscordPlugin); }

	fn answer(&self, request: Request) -> SendBoxedFuture<Result<Response>> {
		let this = self.clone();
		Box::pin(async move {
			let (parts, body) = request.into_parts();
			let body = body.into_bytes().await?;
			this.reply(&parts, &body)
		})
	}

	fn refuse(&self, _: &Request, refusal: MockRefusal) -> Option<Response> {
		match refusal {
			// https://docs.discord.com/developers/topics/opcodes-and-status-codes#http
			MockRefusal::LapsedToken => {
				Self::error(StatusCode::UNAUTHORIZED, 0, "401: Unauthorized")
			}
			MockRefusal::RefusedScope => {
				Self::error(StatusCode::FORBIDDEN, 50_001, "Missing Access")
			}
			MockRefusal::Forbidden => Self::error(
				StatusCode::FORBIDDEN,
				50_013,
				"You lack permissions to perform that action",
			),
			MockRefusal::NotFound => {
				Self::error(StatusCode::NOT_FOUND, 10_003, "Unknown Channel")
			}
			// https://docs.discord.com/developers/topics/rate-limits#exceeding-a-rate-limit
			MockRefusal::Throttled { wait } => Response::with_json(&json!({
				"message": "You are being rate limited.",
				"retry_after": wait.as_secs_f64(),
				"global": false,
			}))
			.unwrap()
			.with_status(StatusCode::TOO_MANY_REQUESTS)
			.with_header("retry-after", &wait.as_secs().to_string()),
			// "502 (GATEWAY UNAVAILABLE)", from a proxy, so assumed no json
			MockRefusal::Unavailable => {
				Response::from_status(StatusCode::BAD_GATEWAY)
			}
			// a bot has no quota, and an id never lapses
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		if let MockEvent::Arrives { .. } = event {
			self.state().say(Self::GENERAL, Self::BILLY, "<@42> hello");
		}
	}
}

/// A bot whose posts are watched.
pub(crate) const SCENE: &str = r#"
<DiscordAccount bx:ref="bot" name="bot" secret="BOT_DISCORD"/>
<Router>
	<Discord account=$entity:bot watch=["posts"] {PostArrivals{hourly: 1000}}/>
</Router>
"#;

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	MockTransport::new(DiscordMock::default())
		.run(SCENE, |scene| async move {
			let threads = scene.handle::<VendorThreads>().await?;
			VendorThreads::run(threads, scene.mock.clone(), DiscordMock::ids())
				.await
		})
		.await
		.unwrap();
}

#[beet::test(timeout_ms = 30_000)]
async fn its_posts_conform() {
	MockTransport::new(DiscordMock::default())
		.run(SCENE, |scene| async move {
			let feed = scene.feed("posts").await?;
			ChangeChecks::new(&scene.mock).feed(&feed).await
		})
		.await
		.unwrap();
}

/// Those who joined a thread are its people, whoever sees its channel.
#[beet::test]
async fn a_thread_has_its_own_people() {
	MockTransport::new(DiscordMock::default())
		.run(SCENE, |scene| async move {
			let threads = scene.handle::<VendorThreads>().await?;
			let thread =
				VendorThreadId::parse(&DiscordMock::SUBTHREAD.to_string())?;
			let people = threads.actors(thread, None).await?;
			people
				.items
				.iter()
				.map(ThreadActor::name)
				.collect::<Vec<_>>()
				.xpect_eq(vec!["beetbot", "billy"]);
			OK
		})
		.await
		.unwrap();
}

/// `examples/chatbot.bsx` with a scripted model: what is said to the bot is
/// answered in the channel it was said in, once.
#[beet::test(timeout_ms = 10_000)]
async fn a_mention_is_answered() {
	const CHATBOT: &str = r#"
<DiscordAccount bx:ref="bot" name="bot" secret="BOT_DISCORD"/>
<Router>
	<ChangeRoutes/>
	<Discord account=$entity:bot watch=["posts"] {PostArrivals}/>
	<Route path="changes/posts/:product/:account/:thread" {(
		VendorThreadRoute,
		MountThreadStore{path:"threads/{product}/{account}/{thread}"},
		HoldThread{source:Document("templates/VendorThread.bsx")}
	)}/>
</Router>
"#;
	let mock = DiscordMock::default();
	let discord = mock.clone();
	MockTransport::new(mock)
		.run(CHATBOT, |scene| async move {
			// 1. the thread the example ships, its model scripted
			let router = scene
				.scripted_thread(include_str!(
					"../examples/templates/VendorThread.bsx"
				))
				.await?;
			// 2. a poll from now, then a mention
			let poll = || Request::get("changes/poll");
			router.exchange(poll()).await.into_result().await?;
			scene.mock.happen(MockEvent::Arrives {
				resource: "posts".into(),
			});
			router.exchange(poll()).await.into_result().await?;
			for _ in 0..500 {
				if !discord.sent().is_empty() {
					break;
				}
				time_ext::sleep_millis(10).await;
			}
			// 3. nothing else is said by asking again
			router.exchange(poll()).await.into_result().await?;
			let sent = discord.sent();
			sent.len().xpect_eq(1);
			sent[0]["channel_id"].xpect_eq(DiscordMock::GENERAL.to_string());
			sent[0]["content"]
				.as_str()
				.unwrap()
				.xpect_contains("you said:")
				.xpect_contains("hello");
			OK
		})
		.await
		.unwrap();
}
