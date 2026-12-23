//! [`TwilioClient`], the Conversations API.
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// One account's
/// [Conversations API](https://www.twilio.com/docs/conversations-classic/api),
/// found on the tag of its [`Twilio`](crate::prelude::Twilio) by a route wanting
/// a call no contract has.
///
/// ```no_run
/// # use beet::prelude::*;
/// # use beet_adapters_twilio::prelude::*;
/// # async fn close(twilio: TwilioClient) -> Result {
/// let path = TwilioClient::path(&[
/// 	"Conversations",
/// 	"CHXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX",
/// ]);
/// twilio
/// 	.post::<serde_json::Value>(
/// 		"close conversation",
/// 		path,
/// 		&[("State", "closed")],
/// 		Resend::Safe,
/// 	)
/// 	.await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Component)]
pub struct TwilioClient {
	api: ApiClient,
}

/// What an account's conversations are made with, by
/// <https://www.twilio.com/docs/conversations-classic/api/configuration-resource>.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TwilioConfiguration {
	pub account_sid: SmolStr,
	/// The service a conversation is of where none is named.
	pub default_chat_service_sid: SmolStr,
}

impl TwilioClient {
	pub fn base() -> Result<Url> {
		Url::parse("https://conversations.twilio.com/v1")
	}

	pub fn new(api: ApiClient) -> Self { Self { api } }

	/// A path beneath the version, each segment escaped.
	pub fn path(segments: &[&str]) -> Url {
		segments
			.iter()
			.fold(Url::coerce(""), |path, segment| path.push(*segment))
	}

	/// # Errors
	/// Errors with an [`ApiError`] where Twilio refuses, as each call here does.
	pub async fn get<T: DeserializeOwned>(
		&self,
		action: &str,
		path: Url,
	) -> Result<T> {
		self.api
			.send(action, Request::get(path), Resend::Safe)
			.await?
			.json()
	}

	/// Make or change something, `fields` in Twilio's own capitals, ie
	/// `FriendlyName`.
	pub async fn post<T: DeserializeOwned>(
		&self,
		action: &str,
		path: Url,
		fields: &[(&str, &str)],
		resend: Resend,
	) -> Result<T> {
		let form =
			fields.iter().fold(Request::get(""), |form, (name, value)| {
				form.with_param(*name, *value)
			});
		let request = Request::post(path)
			.with_header_raw(
				"content-type",
				"application/x-www-form-urlencoded",
			)
			.with_body(form.query_string());
		self.api.send(action, request, resend).await?.json()
	}

	pub async fn delete(&self, action: &str, path: Url) -> Result {
		self.api
			.send(action, Request::delete(path), Resend::Safe)
			.await?;
		OK
	}

	/// A page of a [listing](https://www.twilio.com/docs/usage/twilios-response#response-formats-list-paging-information),
	/// `size` items of it at most.
	pub async fn page<T: DeserializeOwned>(
		&self,
		action: &str,
		path: Url,
		size: usize,
		page: Option<PageCursor>,
	) -> Result<Paged<T>> {
		#[derive(Deserialize)]
		struct Listing {
			meta: Meta,
			/// The items, under whatever `key` says.
			#[serde(flatten)]
			held: serde_json::Map<String, Json>,
		}
		#[derive(Deserialize)]
		struct Meta {
			key: String,
			#[serde(default)]
			next_page_url: Option<String>,
		}
		let path = path.with_param("PageSize", size.to_string());
		// no more of the next page's address is taken than what tells it apart
		let path = match page {
			Some(page) => Url::parse(format!("/?{}", page.as_str()))?
				.params()
				.iter()
				.filter(|param| matches!(&*param.key, "Page" | "PageToken"))
				.fold(path, |mut path, param| {
					path.params_mut()
						.push(param.key.clone(), param.input.clone());
					path
				}),
			None => path,
		};
		let Listing { meta, mut held } = self.get(action, path).await?;
		let items = held.remove(&meta.key).ok_or_else(|| {
			bevyhow!("Twilio's listing holds no `{}`", meta.key)
		})?;
		Paged {
			items: serde_json::from_value(items)?,
			next: meta
				.next_page_url
				.as_deref()
				.and_then(|url| url.split_once('?'))
				.map(|(_, query)| PageCursor::new(query)),
		}
		.xok()
	}

	pub async fn configuration(&self) -> Result<TwilioConfiguration> {
		self.get("get configuration", Self::path(&["Configuration"]))
			.await
	}
}
