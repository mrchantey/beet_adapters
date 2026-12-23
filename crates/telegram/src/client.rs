//! [`TelegramClient`], the Bot API.
use beet::prelude::*;

/// One bot's [Bot API](https://core.telegram.org/bots/api), found on the tag of
/// its [`Telegram`](crate::prelude::Telegram) by a route wanting a method no
/// contract has.
///
/// ```no_run
/// # use beet::prelude::*;
/// # use beet_adapters_telegram::prelude::*;
/// # async fn react(telegram: TelegramClient) -> Result {
/// telegram
/// 	.call::<bool>(
/// 		"setMessageReaction",
/// 		&serde_json::json!({
/// 			"chat_id": 1111111,
/// 			"message_id": 1365,
/// 			"reaction": [{ "type": "emoji", "emoji": "👍" }],
/// 		}),
/// 		Resend::Safe,
/// 	)
/// 	.await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Component)]
pub struct TelegramClient {
	api: ApiClient,
}

/// The bot itself, by <https://core.telegram.org/bots/api#botfullinfo>.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TelegramIdentity {
	pub id: i64,
	pub first_name: SmolStr,
	/// What it is mentioned by, without its `@`.
	#[serde(default)]
	pub username: Option<SmolStr>,
	/// Every other name it is mentioned by.
	#[serde(default)]
	pub active_usernames: Vec<SmolStr>,
}

impl TelegramIdentity {
	/// Whether `username`, without its `@`, is the bot's.
	pub fn is_named(&self, username: &str) -> bool {
		self.username
			.iter()
			.chain(&self.active_usernames)
			.any(|held| held.eq_ignore_ascii_case(username))
	}
}

impl TelegramClient {
	/// Where every method is, by its name after the bot's token.
	pub fn base() -> Result<Url> { Url::parse("https://api.telegram.org") }

	pub fn new(api: ApiClient) -> Self { Self { api } }

	/// Call a method, its arguments as json.
	///
	/// # Errors
	/// Errors with an [`ApiError`] where Telegram refuses, its message
	/// Telegram's own.
	pub async fn call<T: DeserializeOwned>(
		&self,
		method: &str,
		arguments: &impl Serialize,
		resend: Resend,
	) -> Result<T> {
		let request = Request::post(method).with_json_body(arguments)?;
		self.send(method, request, resend).await
	}

	/// Call a method given a file, its arguments as a form.
	pub(crate) async fn submit<T: DeserializeOwned>(
		&self,
		method: &str,
		form: &Multipart,
		resend: Resend,
	) -> Result<T> {
		let (content_type, body) = form.encode_form();
		let request = Request::post(method)
			.with_header_raw("content-type", &content_type)
			.with_body(body);
		self.send(method, request, resend).await
	}

	/// The bot itself.
	pub async fn identity(&self) -> Result<TelegramIdentity> {
		self.call("getMe", &serde_json::json!({}), Resend::Safe)
			.await
	}

	async fn send<T: DeserializeOwned>(
		&self,
		method: &str,
		request: Request,
		resend: Resend,
	) -> Result<T> {
		#[derive(Deserialize)]
		#[serde(bound = "T: DeserializeOwned")]
		struct Answer<T> {
			result: T,
		}
		self.api
			.send(method, request, resend)
			.await?
			.json::<Answer<T>>()?
			.result
			.xok()
	}
}
