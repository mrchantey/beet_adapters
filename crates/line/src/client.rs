//! [`LineClient`], the Messaging API.
use beet::prelude::*;

/// One channel's [Messaging API](https://developers.line.biz/en/reference/messaging-api/),
/// found on the tag of its [`Line`](crate::prelude::Line) by a route wanting a
/// call no contract has.
///
/// ```no_run
/// # use beet::prelude::*;
/// # use beet_adapters_line::prelude::*;
/// # async fn leave(line: LineClient, group: &str) -> Result {
/// let leave = Request::post(format!("v2/bot/group/{group}/leave"));
/// // one it has left already is refused
/// line.call::<Value>("leave group", leave, Resend::Safe).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Component)]
pub struct LineClient {
	api: ApiClient,
}

/// The Official Account itself, by
/// [Get bot info](https://developers.line.biz/en/reference/messaging-api/#get-bot-info).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineIdentity {
	/// What a chat it is in knows it by, ie in a mention.
	pub user_id: SmolStr,
	/// What somebody finds it by, ie `@216ru`.
	pub basic_id: SmolStr,
	pub display_name: SmolStr,
}

/// What an account may send in this month, and has.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect,
)]
pub struct LineQuota {
	/// `None` for one of the few plans with no limit.
	pub limit: Option<u64>,
	/// About how many were sent, each person reached being one. Those reserved
	/// by a delivery still planned are among them.
	pub used: u64,
}

impl LineClient {
	/// Where every call is but reading a file.
	pub fn base() -> Result<Url> { Url::parse("https://api.line.me") }

	/// Where a file is read.
	pub fn files_base() -> Result<Url> {
		Url::parse("https://api-data.line.me")
	}

	pub fn new(api: ApiClient) -> Self { Self { api } }

	/// Ask for anything, its path relative to [`base`](Self::base).
	///
	/// # Errors
	/// Errors with an [`ApiError`] where LINE refuses, its message LINE's own.
	pub async fn call<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
		resend: Resend,
	) -> Result<T> {
		self.api.send(action, request, resend).await?.json()
	}

	/// The Official Account itself.
	pub async fn identity(&self) -> Result<LineIdentity> {
		self.call("get bot info", Request::get("v2/bot/info"), Resend::Safe)
			.await
	}

	/// What it may send in this month
	/// ([limit](https://developers.line.biz/en/reference/messaging-api/#get-quota),
	/// [used](https://developers.line.biz/en/reference/messaging-api/#get-consumption)).
	pub async fn quota(&self) -> Result<LineQuota> {
		/// A limit of the kind `none` holds no value.
		#[derive(Deserialize)]
		struct Limit {
			value: Option<u64>,
		}
		#[derive(Deserialize)]
		#[serde(rename_all = "camelCase")]
		struct Used {
			total_usage: u64,
		}
		let limit = self
			.call::<Limit>(
				"get message limit",
				Request::get("v2/bot/message/quota"),
				Resend::Safe,
			)
			.await?;
		let used = self
			.call::<Used>(
				"get messages sent",
				Request::get("v2/bot/message/quota/consumption"),
				Resend::Safe,
			)
			.await?;
		LineQuota {
			limit: limit.value,
			used: used.total_usage,
		}
		.xok()
	}
}
