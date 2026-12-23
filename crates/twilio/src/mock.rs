//! [`TwilioMock`], Twilio's Conversations written from its documentation, and
//! the suites run against it.
//!
//! Each reply cites its page. What no page says is marked `assumed`.
use crate::link::*;
use crate::posts::*;
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;

/// An account's one conversation service, in memory.
#[derive(Clone)]
pub(crate) struct TwilioMock(Arc<Mutex<State>>);

struct State {
	conversations: Vec<Held>,
	/// Each file by its SID.
	media: BTreeMap<String, (String, Vec<u8>)>,
	/// How many of anything were made, which numbers the next.
	made: usize,
	/// The form of each message made.
	posted: Vec<BTreeMap<String, String>>,
}

struct Held {
	conversation: Json,
	participants: Vec<Json>,
	/// The oldest first.
	messages: Vec<Json>,
	/// When it was last written in.
	last: i64,
}

impl TwilioMock {
	const ACCOUNT: &'static str = "ACaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
	const SERVICE: &'static str = "ISaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
	/// Twilio's own examples of a number of an account's, and of a person's.
	const NUMBER: &'static str = "+15017122661";
	pub const PERSON: &'static str = "+15558675310";
	const OTHER: &'static str = "+15558675311";
	const NEW: &'static str = "+15558675312";
	const FILE: &'static [u8] = b"\x89PNG\r\n\x1a\nmock";
	/// How many were said in the account's own chat at the start.
	const SAID: usize = 230;
	/// When the first of them was said, the rest each a second after.
	const START: i64 = 1_600_000_000;
	/// The most conversations or participants a page holds, fewer than are asked
	/// for, assumed.
	const PAGE: usize = 2;

	/// An id as every one is, two letters of what it names and 32 more.
	pub fn sid(prefix: &str, index: usize) -> String {
		format!("{prefix}{index:032x}")
	}

	/// The conversation one person texts in.
	pub fn texted() -> String { Self::sid("CH", 1) }
	/// The one two people are in.
	pub fn shared() -> String { Self::sid("CH", 2) }
	/// The one somebody in the account's own chat is in.
	pub fn chat() -> String { Self::sid("CH", 3) }
	pub fn alone() -> String { Self::sid("CH", 4) }

	pub fn thread(conversation: &str) -> VendorThreadId {
		VendorThreadId::from_parts(&[conversation]).unwrap()
	}

	fn state(&self) -> MutexGuard<'_, State> { self.0.lock().unwrap() }

	pub fn posted(&self) -> Vec<BTreeMap<String, String>> {
		self.state().posted.clone()
	}

	/// `author` says `text` now, answering the message's SID.
	pub fn says(&self, conversation: &str, author: &str, text: &str) -> String {
		let now = Timestamp::now().secs();
		self.state()
			.say(conversation, author, json!(text), Json::Null, now)
	}

	fn ids() -> VendorThreadMockIds {
		let actor = |id: &str| VendorActor::id(Twilio::ID, id).unwrap();
		let post = |index: usize| {
			VendorPostId::parse(&Self::sid("IM", index)).unwrap()
		};
		VendorThreadMockIds {
			thread: Self::thread(&Self::chat()),
			posts: (1..=Self::SAID).map(post).collect(),
			file: Some((post(2), Self::FILE.to_vec())),
			threads: [
				Self::texted(),
				Self::shared(),
				Self::chat(),
				Self::alone(),
			]
			.map(|id| Self::thread(&id))
			.to_vec(),
			actors: ["smee", "wendy", "hook"].map(actor).to_vec(),
			person: actor(Self::NEW),
		}
	}

	/// <https://www.twilio.com/docs/usage/twilios-response#response-formats-exceptions>
	fn error(status: u16, code: u32, message: &str) -> Response {
		Response::with_json(&json!({
			"code": code,
			"message": message,
			"more_info": format!("https://www.twilio.com/docs/errors/{code}"),
			"status": status,
		}))
		.unwrap()
		.with_status(StatusCode::new(status))
	}

	/// A page of a listing, by
	/// <https://www.twilio.com/docs/usage/twilios-response#response-formats-list-paging-information>.
	fn page(
		key: &str,
		items: Vec<Json>,
		parts: &RequestParts,
		most: usize,
	) -> Result<Response> {
		let size = parts
			.get_param("PageSize")
			.map_or(50.xok(), str::parse::<usize>)?;
		if size == 0 || size > most {
			return Self::error(400, 20001, "Page size is invalid").xok();
		}
		let held = match key {
			"messages" => size,
			_ => size.min(Self::PAGE),
		};
		let page = parts
			.get_param("Page")
			.map_or(0.xok(), str::parse::<usize>)?;
		let start = match (page, parts.get_param("PageToken")) {
			(0, None) => 0,
			// a page is found by its token, and its number is "simply for
			// client state"
			(_, Some(token)) => {
				token.strip_prefix("PA").unwrap().parse::<usize>()?
			}
			_ => return Self::error(400, 20006, "Invalid page").xok(),
		};
		let end = (start + held).min(items.len());
		let url = parts.url().to_string();
		let url = url.split('?').next().unwrap_or_default();
		let next = (end < items.len()).then(|| {
			format!("{url}?PageSize={size}&Page={}&PageToken=PA{end}", page + 1)
		});
		Response::with_json(&json!({
			"meta": {
				"page": page,
				"page_size": size,
				"first_page_url": format!("{url}?PageSize={size}&Page=0"),
				"previous_page_url": null,
				"url": format!("{url}?PageSize={size}&Page={page}"),
				"next_page_url": next,
				"key": key,
			},
			key: &items[start.min(end)..end],
		}))
	}

	fn reply(&self, parts: &RequestParts, body: &[u8]) -> Result<Response> {
		let path = parts
			.url()
			.path()
			.iter()
			.map(SmolStr::as_str)
			.collect::<Vec<_>>();
		let host = parts.url().host().unwrap_or_default().to_string();
		let is_authorized = parts
			.headers
			.first_raw("authorization")
			.is_some_and(|held| held.starts_with("Basic "));
		if host == "media.us1.twilio.com" {
			return self.content(&path, is_authorized);
		}
		if !is_authorized {
			return Self::error(401, 20003, "Authenticate").xok();
		}
		if host == "mcs.us1.twilio.com" {
			return self.media(parts, &path, body);
		}
		if host != "conversations.twilio.com" {
			return Self::error(404, 20404, "Not found").xok();
		}
		// a service's own path and the default's answer alike
		let path = match path.as_slice() {
			["v1", "Services", service, rest @ ..] => {
				if *service != Self::SERVICE {
					return Self::error(404, 50350, "Service not found").xok();
				}
				rest
			}
			["v1", rest @ ..] => rest,
			_ => return Self::error(404, 20404, "Not found").xok(),
		};
		// each write is a form, by
		// https://www.twilio.com/docs/usage/requests-to-twilio
		let form = match *parts.method() == HttpMethod::Post {
			true => {
				let content_type =
					parts.headers.first_raw("content-type").unwrap_or_default();
				if content_type != "application/x-www-form-urlencoded" {
					return Self::error(400, 20001, "Unknown parameters").xok();
				}
				RequestParams::parse_query(core::str::from_utf8(body)?)
					.iter()
					.map(|param| match &param.input {
						ParamInput::Text(text) => {
							(param.key.to_string(), text.to_string())
						}
						input => panic!("a form holds text, not {input:?}"),
					})
					.collect()
			}
			false => BTreeMap::new(),
		};
		self.state().reply(parts, path, form)
	}

	/// <https://www.twilio.com/docs/conversations-classic/api/media-resource>
	fn media(
		&self,
		parts: &RequestParts,
		path: &[&str],
		body: &[u8],
	) -> Result<Response> {
		let mut state = self.state();
		let sid = match (*parts.method(), path) {
			(HttpMethod::Post, ["v1", "Services", Self::SERVICE, "Media"]) => {
				let size = parts.headers.first_raw("content-size");
				let content_type = parts.headers.first_raw("content-type");
				let (Some(size), Some(content_type)) = (size, content_type)
				else {
					return Self::error(400, 50511, "Invalid media").xok();
				};
				assert_eq!(size.parse::<usize>()?, body.len());
				state.keep(content_type, body.to_vec())
			}
			(
				HttpMethod::Get,
				["v1", "Services", Self::SERVICE, "Media", sid],
			) => sid.to_string(),
			_ => return Self::error(404, 20404, "Not found").xok(),
		};
		let Some((content_type, bytes)) = state.media.get(&sid) else {
			return Self::error(404, 50507, "Media not found").xok();
		};
		let url = format!(
			"https://mcs.us1.twilio.com/v1/Services/{}/Media/{sid}",
			Self::SERVICE
		);
		Response::with_json(&json!({
			"sid": sid,
			"account_sid": Self::ACCOUNT,
			"service_sid": Self::SERVICE,
			"date_created": "2015-12-16T22:18:37Z",
			"date_updated": null,
			"channel_sid": null,
			"message_sid": null,
			"size": bytes.len(),
			"content_type": content_type,
			"file_name": null,
			"author": "sender",
			"url": url,
			"links": {
				"content": format!("{url}/Content"),
				// its host is assumed
				"content_direct_temporary":
					format!("https://media.us1.twilio.com/{sid}?Expires=1"),
			},
		}))
	}

	/// What a signed address holds, which wants no key.
	fn content(&self, path: &[&str], is_authorized: bool) -> Result<Response> {
		assert!(!is_authorized, "a signed address was sent the key");
		let state = self.state();
		match path {
			[sid] if state.media.contains_key(*sid) => {
				let (content_type, bytes) = &state.media[*sid];
				Response::ok()
					.with_header("content-type", content_type)
					.with_body(bytes.clone())
			}
			_ => Response::from_status(StatusCode::NOT_FOUND),
		}
		.xok()
	}
}

impl State {
	fn next(&mut self, prefix: &str) -> String {
		self.made += 1;
		TwilioMock::sid(prefix, 1_000 + self.made)
	}

	fn keep(&mut self, content_type: &str, bytes: Vec<u8>) -> String {
		let sid = self.next("ME");
		self.media.insert(sid.clone(), (content_type.into(), bytes));
		sid
	}

	fn find(&mut self, sid: &str) -> Option<&mut Held> {
		self.conversations
			.iter_mut()
			.find(|held| held.conversation["sid"] == sid)
	}

	/// <https://www.twilio.com/docs/conversations-classic/api/conversation-resource>
	fn converse(&mut self, name: Option<&str>, created: i64) -> Json {
		let sid =
			TwilioMock::sid("CH", 1 + self.conversations.len() + self.made);
		let created_text = Timestamp::from_secs(created).format_iso8601_secs();
		let conversation = json!({
			"sid": sid,
			"account_sid": TwilioMock::ACCOUNT,
			"chat_service_sid": TwilioMock::SERVICE,
			"messaging_service_sid": "MGaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
			"friendly_name": name,
			"unique_name": null,
			"attributes": "{}",
			"date_created": created_text,
			"date_updated": created_text,
			"state": "active",
			"timers": {},
			"bindings": {},
			"url": format!(
				"https://conversations.twilio.com/v1/Conversations/{sid}"
			),
		});
		self.conversations.push(Held {
			conversation: conversation.clone(),
			participants: Vec::new(),
			messages: Vec::new(),
			last: created,
		});
		conversation
	}

	/// <https://www.twilio.com/docs/conversations-classic/api/conversation-participant-resource>,
	/// `None` where the pair of numbers talk in another conversation.
	fn join(
		&mut self,
		conversation: &str,
		identity: Option<&str>,
		address: Option<(&str, &str)>,
	) -> Option<Json> {
		let is_taken = address.is_some_and(|(address, proxy)| {
			self.conversations.iter().any(|held| {
				held.conversation["state"] != "closed"
					&& held.participants.iter().any(|held| {
						let binding = &held["messaging_binding"];
						binding["address"] == address
							&& binding["proxy_address"] == proxy
					})
			})
		});
		if is_taken {
			return None;
		}
		let sid = self.next("MB");
		let participant = json!({
			"account_sid": TwilioMock::ACCOUNT,
			"conversation_sid": conversation,
			"sid": sid,
			"identity": identity,
			"attributes": "{}",
			"messaging_binding": address.map(|(address, proxy)| json!({
				"type": match address.starts_with("whatsapp:") {
					true => "whatsapp",
					false => "sms",
				},
				"address": address,
				"proxy_address": proxy,
			})),
			"role_sid": "RLaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
			"date_created": "2015-12-16T22:18:37Z",
			"date_updated": "2015-12-16T22:18:38Z",
			"last_read_message_index": null,
			"last_read_timestamp": null,
		});
		let held = self.find(conversation).unwrap();
		held.participants.push(participant.clone());
		participant.xsome()
	}

	/// <https://www.twilio.com/docs/conversations-classic/api/conversation-message-resource>
	fn say(
		&mut self,
		conversation: &str,
		author: &str,
		body: Json,
		media: Json,
		time: i64,
	) -> String {
		let count = self
			.conversations
			.iter()
			.map(|held| held.messages.len())
			.sum::<usize>();
		let sid = TwilioMock::sid("IM", count + 1 + self.made);
		let held = self.find(conversation).unwrap();
		let participant = held
			.participants
			.iter()
			.find(|held| {
				held["identity"] == author
					|| held["messaging_binding"]["address"] == author
			})
			.map(|held| held["sid"].clone());
		held.messages.push(json!({
			"sid": sid,
			"account_sid": TwilioMock::ACCOUNT,
			"conversation_sid": conversation,
			"body": body,
			"media": media,
			"author": author,
			"participant_sid": participant,
			"attributes": "{}",
			"date_created": Timestamp::from_secs(time).format_iso8601_secs(),
			"date_updated": null,
			"index": held.messages.len(),
			"delivery": null,
			"content_sid": null,
		}));
		held.last = held.last.max(time);
		sid
	}

	fn media_of(&self, sid: &str) -> Json {
		let (content_type, bytes) = &self.media[sid];
		// "`content_type` with the MIME type of the media, `filename` with the
		// name of the media, `sid` with the SID of the Media resource, and
		// `size`"
		json!([{
			"sid": sid,
			"size": bytes.len(),
			"content_type": content_type,
			"filename": null,
		}])
	}

	fn reply(
		&mut self,
		parts: &RequestParts,
		path: &[&str],
		form: BTreeMap<String, String>,
	) -> Result<Response> {
		let field = |name: &str| form.get(name).map(String::as_str);
		let gone = |code| TwilioMock::error(404, code, "Not found");
		if let ["Conversations", sid, ..] = path
			&& self.find(sid).is_none()
		{
			return gone(50350).xok();
		}
		match (*parts.method(), path) {
			// https://www.twilio.com/docs/conversations-classic/api/configuration-resource
			(HttpMethod::Get, ["Configuration"]) => {
				Response::with_json(&json!({
					"account_sid": TwilioMock::ACCOUNT,
					"default_chat_service_sid": TwilioMock::SERVICE,
					"default_messaging_service_sid":
						"MGaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
					"default_inactive_timer": null,
					"default_closed_timer": null,
				}))
			}
			// "sorted by recent message activity"
			(HttpMethod::Get, ["Conversations"]) => {
				let mut held = self
					.conversations
					.iter()
					.map(|held| (held.last, held.conversation.clone()))
					.collect::<Vec<_>>();
				held.sort_by_key(|(last, _)| core::cmp::Reverse(*last));
				let items = held.into_iter().map(|(_, held)| held).collect();
				TwilioMock::page("conversations", items, parts, 100)
			}
			(HttpMethod::Post, ["Conversations"]) => {
				let now = Timestamp::now().secs();
				let made = self.converse(field("FriendlyName"), now);
				Response::with_json(&made)?
					.with_status(StatusCode::CREATED)
					.xok()
			}
			(HttpMethod::Delete, ["Conversations", sid]) => {
				self.conversations
					.retain(|held| held.conversation["sid"] != *sid);
				Response::from_status(StatusCode::NO_CONTENT).xok()
			}
			(HttpMethod::Get, ["Conversations", sid, "Participants"]) => {
				let items = self.find(sid).unwrap().participants.clone();
				TwilioMock::page("participants", items, parts, 100)
			}
			(HttpMethod::Post, ["Conversations", sid, "Participants"]) => {
				let address = field("MessagingBinding.Address")
					.zip(field("MessagingBinding.ProxyAddress"));
				match self.join(sid, field("Identity"), address) {
					Some(made) => Response::with_json(&made)?
						.with_status(StatusCode::CREATED),
					// https://www.twilio.com/docs/api/errors/50416, its status
					// assumed
					None => TwilioMock::error(
						409,
						50416,
						"A binding for this participant and proxy address \
						 already exists",
					),
				}
				.xok()
			}
			// https://www.twilio.com/docs/conversations-classic/api/participant-conversation-resource
			(HttpMethod::Get, ["ParticipantConversations"]) => {
				let items = self.memberships(
					parts.get_param("Address"),
					parts.get_param("Identity"),
				);
				TwilioMock::page("conversations", items, parts, 50)
			}
			(HttpMethod::Get, ["Conversations", sid, "Messages"]) => {
				let mut items = self.find(sid).unwrap().messages.clone();
				if parts.get_param("Order") == Some("desc") {
					items.reverse();
				}
				TwilioMock::page("messages", items, parts, 100)
			}
			(HttpMethod::Post, ["Conversations", sid, "Messages"]) => {
				let body = field("Body");
				if body.is_some_and(|body| body.encode_utf16().count() > 1_600)
				{
					return TwilioMock::error(400, 50504, "Body is too long")
						.xok();
				}
				let media = match field("MediaSid") {
					Some(media) if self.media.contains_key(media) => {
						self.media_of(media)
					}
					Some(_) => return gone(50507).xok(),
					None => Json::Null,
				};
				assert!(body.is_some() || !media.is_null());
				self.posted.push(form.clone());
				let made = self.say(
					sid,
					field("Author").unwrap_or("system"),
					json!(body),
					media,
					Timestamp::now().secs(),
				);
				let messages = &self.find(sid).unwrap().messages;
				assert_eq!(messages.last().unwrap()["sid"], made);
				Response::with_json(messages.last().unwrap())?
					.with_status(StatusCode::CREATED)
					.xok()
			}
			(method, ["Conversations", sid, "Messages", message]) => {
				let held = self.find(sid).unwrap();
				let place = held
					.messages
					.iter()
					.position(|held| held["sid"] == *message);
				match (method, place) {
					(_, None) => gone(50500).xok(),
					(HttpMethod::Post, Some(place)) => {
						let message = &mut held.messages[place];
						message["body"] = json!(field("Body"));
						Response::with_json(message)
					}
					(HttpMethod::Delete, Some(place)) => {
						held.messages.remove(place);
						// so no later one takes its number
						self.made += 1;
						Response::from_status(StatusCode::NO_CONTENT).xok()
					}
					_ => gone(20404).xok(),
				}
			}
			_ => gone(20404).xok(),
		}
	}

	fn memberships(
		&self,
		address: Option<&str>,
		identity: Option<&str>,
	) -> Vec<Json> {
		self.conversations
			.iter()
			.flat_map(|held| {
				held.participants.iter().map(move |person| (held, person))
			})
			.filter(|(_, person)| {
				address.is_some_and(|address| {
					person["messaging_binding"]["address"] == address
				}) || identity
					.is_some_and(|identity| person["identity"] == identity)
			})
			.map(|(held, person)| {
				let conversation = &held.conversation;
				json!({
					"account_sid": TwilioMock::ACCOUNT,
					"chat_service_sid": TwilioMock::SERVICE,
					"conversation_sid": conversation["sid"],
					"participant_sid": person["sid"],
					"conversation_friendly_name": conversation["friendly_name"],
					"conversation_state": conversation["state"],
					"conversation_timers": {},
					"participant_identity": person["identity"],
					"participant_messaging_binding":
						person["messaging_binding"],
				})
			})
			.collect()
	}
}

impl Default for TwilioMock {
	fn default() -> Self {
		let mut state = State {
			conversations: Vec::new(),
			media: default(),
			made: 0,
			posted: Vec::new(),
		};
		// 1. one person texting, their number the only name there is
		for name in [None, Some("Friendly Conversation"), None, None] {
			state.converse(name, Self::START - 100);
		}
		let [texted, shared, chat] =
			[Self::texted(), Self::shared(), Self::chat()];
		let numbers = |person| Some((person, Self::NUMBER));
		state.join(&texted, None, numbers(Self::PERSON)).unwrap();
		// 2. another beside somebody in the account's own chat
		state.join(&shared, None, numbers(Self::OTHER)).unwrap();
		state.join(&shared, Some("smee"), None).unwrap();
		state.join(&shared, Some("hook"), None).unwrap();
		// 3. one with nobody texted, whose messages can be changed
		for person in ["smee", "wendy", "hook"] {
			state.join(&chat, Some(person), None).unwrap();
		}
		// 4. and one of those alone
		state.join(&Self::alone(), Some("wendy"), None).unwrap();
		let file = state.keep("image/png", Self::FILE.to_vec());
		// so ids are numbered from the first message
		let made = core::mem::take(&mut state.made);
		for index in 1..=Self::SAID {
			let media = match index {
				2 => state.media_of(&file),
				_ => Json::Null,
			};
			let time = Self::START + index as i64;
			let text = json!(format!("said {index}"));
			state.say(&chat, "smee", text, media, time);
		}
		state.made = made;
		Self(Arc::new(Mutex::new(state)))
	}
}

impl VendorMock for TwilioMock {
	fn install(&self, app: &mut App) { app.add_plugins(TwilioPlugin); }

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
			MockRefusal::LapsedToken => Self::error(401, 20003, "Authenticate"),
			// https://www.twilio.com/docs/api/errors/20403
			MockRefusal::RefusedScope | MockRefusal::Forbidden => {
				Self::error(403, 20403, "Forbidden")
			}
			// https://www.twilio.com/docs/api/errors/50350
			MockRefusal::NotFound => {
				Self::error(404, 50350, "Conversation not found")
			}
			// https://www.twilio.com/docs/api/errors/20429 names no wait, so
			// the suite's own stands in for one
			MockRefusal::Throttled { wait } => {
				Self::error(429, 20429, "Too many requests")
					.with_header("retry-after", &wait.as_secs().to_string())
			}
			// https://www.twilio.com/docs/api/errors/20503
			MockRefusal::Unavailable => {
				Self::error(503, 20503, "Service unavailable")
			}
			// it counts requests at once alone, and a time never lapses
			MockRefusal::QuotaSpent | MockRefusal::CursorExpired => {
				return None;
			}
		}
		.xsome()
	}

	fn happen(&self, event: MockEvent) {
		if let MockEvent::Arrives { .. } = event {
			self.says(&Self::texted(), Self::PERSON, "Ahoy there!");
		}
	}
}

const ACCOUNT: &str = r#"
<TwilioAccount bx:ref="shop" name="shop"
	key="SKaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" secret="SHOP_TWILIO"/>"#;

async fn run(
	mock: TwilioMock,
	props: &str,
	test: impl 'static + AsyncFnOnce(MockScene) -> Result,
) {
	let scene = format!(
		"{ACCOUNT}<Router><Twilio account=$entity:shop {props} \
		 watch=[\"posts\"] {{PostArrivals{{hourly: 1000}}}}/></Router>"
	);
	MockTransport::new(mock)
		.run(&scene, |scene| async move { test(scene).await })
		.await
		.unwrap();
}

const NUMBERED: &str = r#"number="+15017122661" author="beet""#;

#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform() {
	run(default(), NUMBERED, async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		VendorThreads::run(threads, scene.mock.clone(), TwilioMock::ids()).await
	})
	.await;
}

/// In a service of its own, and as `system`.
#[beet::test(timeout_ms = 30_000)]
async fn its_threads_conform_in_a_service() {
	let props = r#"number="+15017122661"
		service="ISaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa""#;
	run(default(), props, async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		VendorThreads::run(threads, scene.mock.clone(), TwilioMock::ids()).await
	})
	.await;
}

#[beet::test(timeout_ms = 30_000)]
async fn its_posts_conform() {
	run(default(), NUMBERED, async |scene| {
		let feed = scene.feed("posts").await?;
		ChangeChecks::new(&scene.mock).feed(&feed).await
	})
	.await;
}

/// A quiet account is two short requests, whoever wrote in the past.
#[beet::test(timeout_ms = 10_000)]
async fn a_quiet_account_is_asked_little() {
	run(default(), NUMBERED, async |scene| {
		let feed = scene.feed("posts").await?;
		feed.pass().await?;
		let asked = scene.mock.calls().len();
		feed.pass().await?.landed.xpect_eq(0);
		(scene.mock.calls().len() - asked).xpect_eq(2);
		OK
	})
	.await;
}

/// Somebody alone with the account speaks to it, and in company is heard only
/// where they name it. What the account says is told to nobody.
#[beet::test(timeout_ms = 10_000)]
async fn who_is_spoken_to() {
	let mock = TwilioMock::default();
	let twilio = mock.clone();
	run(mock, NUMBERED, async move |scene| {
		let tag = Twilio {
			account: Entity::PLACEHOLDER,
			number: None,
			author: Some("beet".into()),
			service: None,
			verbs: Vec::new(),
			watch: Vec::new(),
		};
		let client = scene
			.world()
			.with_state::<Query<&TwilioClient>, _>(|clients| {
				clients.single().cloned()
			})
			.await?;
		let posts = TwilioPosts(TwilioLink::new(client, "shop", &tag));
		let start = posts.start().await?;
		let shared = TwilioMock::shared();
		twilio.says(&TwilioMock::texted(), TwilioMock::PERSON, "hello");
		twilio.says(&shared, "smee", "beet is a vegetable");
		twilio.says(&shared, TwilioMock::OTHER, "@Beet, are you there?");
		twilio.says(&shared, "beet", "I am");
		let ChangePoll::Changes { changes, .. } = posts.poll(start).await?
		else {
			panic!("a time never lapses");
		};
		let mut heard = changes
			.iter()
			.map(PostArrival::from_change)
			.collect::<Result<Vec<_>>>()?
			.into_iter()
			.map(|arrival| {
				let PostEvent::Posted(post) = arrival.event else {
					panic!("a post was said, not changed");
				};
				(post.text, arrival.addressed, arrival.thread.name.unwrap())
			})
			.collect::<Vec<_>>();
		heard.sort_by(|a, b| a.0.cmp(&b.0));
		heard.xpect_eq(vec![
			(
				"@Beet, are you there?".to_string(),
				true,
				"Friendly Conversation".into(),
			),
			(
				"beet is a vegetable".to_string(),
				false,
				"Friendly Conversation".into(),
			),
			("hello".to_string(), true, TwilioMock::PERSON.into()),
		]);
		OK
	})
	.await;
}

/// Words and a file are two messages, the words as they read. A file somebody
/// texted could not be sent is refused before anything is said.
#[beet::test(timeout_ms = 10_000)]
async fn words_go_beside_a_file() {
	let mock = TwilioMock::default();
	let twilio = mock.clone();
	run(mock, NUMBERED, async move |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let send = |thread: String, size: usize| {
			let file = IntoPost::Bytes {
				media_type: MediaType::Png,
				bytes: vec![1; size],
				file_stem: None,
			};
			threads.send(
				TwilioMock::thread(&thread),
				vec!["**hello** there".into(), file],
				None,
				CallToken::mint(),
			)
		};
		send(TwilioMock::texted(), 8).await?.len().xpect_eq(2);
		let posted = twilio.posted();
		posted[0]["Body"].as_str().xpect_eq("hello there");
		posted[0]["Author"].as_str().xpect_eq("beet");
		posted[0].contains_key("MediaSid").xpect_false();
		posted[1].contains_key("Body").xpect_false();
		posted[1]["MediaSid"].as_str().xpect_starts_with("ME");

		const TEXTED: usize = 5 * 1024 * 1024;
		let refused = send(TwilioMock::texted(), TEXTED + 1).await.unwrap_err();
		matches!(
			refused.downcast_ref::<VendorThreadError>(),
			Some(VendorThreadError::FileTooLarge { limit: TEXTED, .. })
		)
		.xpect_true();
		twilio.posted().len().xpect_eq(2);
		// those of the account's own chat are sent it
		send(TwilioMock::chat(), TEXTED + 1)
			.await?
			.len()
			.xpect_eq(2);
		OK
	})
	.await;
}

/// What somebody was texted is theirs, and is changed nowhere.
#[beet::test(timeout_ms = 10_000)]
async fn a_text_is_not_taken_back() {
	run(default(), NUMBERED, async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let send = |thread: String| {
			threads.send(
				TwilioMock::thread(&thread),
				vec!["hello".into()],
				None,
				CallToken::mint(),
			)
		};
		let thread = TwilioMock::thread(&TwilioMock::shared());
		let sent = send(TwilioMock::shared()).await?;
		threads
			.edit(thread.clone(), sent[0].clone(), "goodbye".into())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains(TwilioMock::OTHER);
		threads
			.delete(thread, sent[0].clone())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("nor taken back");
		// where nobody was texted it is
		let thread = TwilioMock::thread(&TwilioMock::chat());
		let sent = send(TwilioMock::chat()).await?;
		threads
			.edit(thread.clone(), sent[0].clone(), "goodbye".into())
			.await?;
		threads.delete(thread, sent[0].clone()).await
	})
	.await;
}

/// A person is found where they are already talking, and one who is among
/// others through the number leaves no empty conversation behind.
#[beet::test(timeout_ms = 10_000)]
async fn opens_with_a_person() {
	run(default(), NUMBERED, async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		let open = |person: &str| {
			threads.open(VendorActor::id(Twilio::ID, person).unwrap())
		};
		let held = open(TwilioMock::PERSON).await?;
		held.id.xpect_eq(TwilioMock::thread(&TwilioMock::texted()));
		held.name.as_deref().xpect_eq(Some(TwilioMock::PERSON));
		open("wendy")
			.await?
			.id
			.xpect_eq(TwilioMock::thread(&TwilioMock::alone()));
		let count =
			async || Paged::stream(|page| threads.list(page)).count().await;
		let before = count().await;
		open(TwilioMock::OTHER)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("only one of");
		count().await.xpect_eq(before);
		// by WhatsApp it is another address, from the same number there
		open(&format!("whatsapp:{}", TwilioMock::OTHER))
			.await?
			.kind
			.xpect_eq(VendorThreadKind::Direct);
		OK
	})
	.await;
	// with no number there is none to text from
	run(default(), "", async |scene| {
		let threads = scene.handle::<VendorThreads>().await?;
		threads
			.open(VendorActor::id(Twilio::ID, TwilioMock::PERSON)?)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("`number`");
		OK
	})
	.await;
}

/// `examples/chatbot.bsx` with a scripted model: a text is answered in its
/// conversation, once.
#[beet::test(timeout_ms = 10_000)]
async fn a_text_is_answered() {
	let chatbot = format!(
		r#"{ACCOUNT}
<Router>
	<ChangeRoutes/>
	<Twilio account=$entity:shop watch=["posts"] {{PostArrivals}}/>
	<Route path="changes/posts/:product/:account/:thread" {{(
		VendorThreadRoute,
		MountThreadStore{{path:"threads/{{product}}/{{account}}/{{thread}}"}},
		HoldThread{{source:Document("templates/VendorThread.bsx")}}
	)}}/>
</Router>"#
	);
	let mock = TwilioMock::default();
	let twilio = mock.clone();
	MockTransport::new(mock)
		.run(&chatbot, |scene| async move {
			let router = scene
				.scripted_thread(include_str!(
					"../examples/templates/VendorThread.bsx"
				))
				.await?;
			// a poll from now, then a text
			let poll = || Request::get("changes/poll");
			router.exchange(poll()).await.into_result().await?;
			twilio.says(&TwilioMock::texted(), TwilioMock::PERSON, "hello");
			router.exchange(poll()).await.into_result().await?;
			for _ in 0..500 {
				if !twilio.posted().is_empty() {
					break;
				}
				time_ext::sleep_millis(10).await;
			}
			// its own answer is no message to it
			router.exchange(poll()).await.into_result().await?;
			let posted = twilio.posted();
			posted.len().xpect_eq(1);
			posted[0]["Author"].as_str().xpect_eq("system");
			posted[0]["Body"].is_empty().xpect_false();
			OK
		})
		.await
		.unwrap();
}
