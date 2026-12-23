//! [`SlackClient`], Slack's Web API.
use beet::prelude::*;

/// One workspace's [Web API](https://docs.slack.dev/apis/web-api), found on the
/// tag of its [`Slack`](crate::prelude::Slack) by a route wanting a method no contract has.
///
/// ```no_run
/// # use beet::prelude::*;
/// # use beet_adapters_slack::prelude::*;
/// # async fn react(slack: SlackClient) -> Result {
/// slack
/// 	.write::<serde_json::Value>(
/// 		"reactions.add",
/// 		&serde_json::json!({
/// 			"channel": "C123ABC456",
/// 			"timestamp": "1503435956.000247",
/// 			"name": "thumbsup",
/// 		}),
/// 		Resend::Safe,
/// 	)
/// 	.await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Component)]
pub struct SlackClient {
	api: ApiClient,
}

/// Whose token it is, by <https://docs.slack.dev/reference/methods/auth.test>.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SlackIdentity {
	/// The bot's own user, ie `U123ABC456`.
	pub user_id: SmolStr,
	/// Its handle.
	pub user: SmolStr,
	pub team_id: SmolStr,
	/// The workspace's name.
	pub team: SmolStr,
}

impl SlackClient {
	/// Where every method is, by its name.
	pub fn base() -> Result<Url> { Url::parse("https://slack.com/api") }

	pub fn new(api: ApiClient) -> Self { Self { api } }

	/// Ask a method that reads, its arguments in the url.
	///
	/// # Errors
	/// Errors with an [`ApiError`] where Slack refuses, its code Slack's own.
	pub async fn read<T: DeserializeOwned>(
		&self,
		method: &str,
		params: &[(&str, &str)],
	) -> Result<T> {
		let request = params
			.iter()
			.fold(Request::get(method), |request, (name, value)| {
				request.with_param(*name, *value)
			});
		self.api.send(method, request, Resend::Safe).await?.json()
	}

	/// Call a method that writes, its arguments as json.
	///
	/// # Errors
	/// Errors with an [`ApiError`] where Slack refuses, its code Slack's own.
	pub async fn write<T: DeserializeOwned>(
		&self,
		method: &str,
		arguments: &impl Serialize,
		resend: Resend,
	) -> Result<T> {
		let request = Request::post(method).with_json_body(arguments)?;
		self.api.send(method, request, resend).await?.json()
	}

	/// Call a method that takes no json, its arguments as a form.
	///
	/// # Errors
	/// Errors with an [`ApiError`] where Slack refuses, its code Slack's own.
	pub async fn submit<T: DeserializeOwned>(
		&self,
		method: &str,
		params: &[(&str, &str)],
		resend: Resend,
	) -> Result<T> {
		self.post(method, params, resend).await?.json()
	}

	/// Whose token it is.
	pub async fn identity(&self) -> Result<SlackIdentity> {
		self.submit("auth.test", &[], Resend::Safe).await
	}

	/// The time by Slack's clock, to the second before, else by this one.
	pub(crate) async fn clock(&self) -> Result<Timestamp> {
		self.post("auth.test", &[], Resend::Safe)
			.await?
			.headers
			.first_raw("date")
			.and_then(Timestamp::parse_http_date)
			.unwrap_or_else(Timestamp::now)
			.xok()
	}

	async fn post(
		&self,
		method: &str,
		params: &[(&str, &str)],
		resend: Resend,
	) -> Result<ApiResponse> {
		let form =
			params.iter().fold(Request::get(""), |form, (name, value)| {
				form.with_param(*name, *value)
			});
		let request = Request::post(method)
			.with_header_raw(
				"content-type",
				"application/x-www-form-urlencoded",
			)
			.with_body(form.query_string());
		self.api.send(method, request, resend).await
	}
}
