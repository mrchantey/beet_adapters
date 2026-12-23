//! [`DiscordHttpClient`], every rest call as a typed request.
use crate::prelude::*;
use beet::exports::bevy::ecs::system::SystemParam;
use beet::prelude::*;
use twilight_model::channel::message::Message;

/// Sends any [`IntoDiscordRequest`] as the bot of a [`Discord`] tag, which
/// lands it on its own entity.
///
/// A rate limit is waited for and a read asked again, as [`ApiClient`] does.
#[derive(Debug, Clone, Component)]
pub struct DiscordHttpClient {
	api: ApiClient,
}

/// Finds the client a route reaches Discord with.
#[derive(SystemParam)]
struct DiscordHttpClients<'w, 's> {
	clients: Query<'w, 's, &'static DiscordHttpClient>,
	above: AncestorQuery<'w, 's, &'static DiscordHttpClient>,
	routers: AncestorQuery<'w, 's, Entity, With<Router>>,
	children: Query<'w, 's, &'static Children>,
}

impl DiscordHttpClient {
	/// <https://docs.discord.com/developers/reference#user-agent>, without
	/// which Discord may refuse to answer.
	const USER_AGENT: &'static str = concat!(
		"DiscordBot (https://github.com/mrchantey/beet_adapters, ",
		env!("CARGO_PKG_VERSION"),
		")"
	);

	/// <https://docs.discord.com/developers/reference#api-reference-base-url>
	pub(crate) fn base() -> Result<Url> {
		Url::parse("https://discord.com/api/v10")
	}

	/// A client sending through `api`, at the 50 requests a second
	/// <https://docs.discord.com/developers/topics/rate-limits#global-rate-limit>
	/// allows.
	pub fn new(api: ApiClient) -> Self {
		Self {
			api: api.with_header("user-agent", Self::USER_AGENT).with_pace(
				Pace {
					at_once: 50,
					per_second: 50,
					per_minute: 3_000,
				},
			),
		}
	}

	/// The client a route answering `request` reaches Discord with: that of the
	/// [`Discord`] tag the request arrived by, else the nearest at or above
	/// `caller`, else the first beneath the same router.
	///
	/// ## Errors
	///
	/// Errors where there is none.
	pub async fn of(caller: &AsyncEntity, request: &Request) -> Result<Self> {
		if let Some(arrival) = DiscordArrival::of(request) {
			return arrival.tag().get_cloned::<Self>().await;
		}
		caller
			.with_state::<DiscordHttpClients, _>(|caller, query| {
				let beside = || {
					let router = query.routers.get(caller).ok()?;
					query
						.children
						.iter_descendants(router)
						.find_map(|entity| query.clients.get(entity).ok())
				};
				query.above.get(caller).ok().or_else(beside).cloned()
			})
			.await?
			.ok_or_else(|| {
				bevyhow!("no `<Discord/>` is beneath this route's router")
			})
	}

	/// Send a typed request and read its answer.
	///
	/// ## Errors
	///
	/// Errors with an [`ApiError`] where Discord refuses it.
	pub async fn send<R: IntoDiscordRequest>(
		&self,
		request: R,
	) -> Result<R::Output> {
		// 1. whether it may be asked again
		let resend = request.resend();
		let DiscordRequest {
			method,
			path,
			action,
			body,
		} = request.into_discord_request()?;
		let resend = resend.unwrap_or(match method {
			HttpMethod::Post => Resend::Once {
				look: "look in Discord",
			},
			_ => Resend::Safe,
		});
		// 2. the request
		let request = Request::new(method, path);
		let request = match body {
			RequestBody::None => request,
			RequestBody::Json(value) => request.with_json_body(&value)?,
			RequestBody::Form(form) => {
				let (content_type, body) = form.encode_form();
				request
					.with_header_raw("content-type", &content_type)
					.with_body(body)
			}
		};
		// 3. its answer
		let response = self.api.send(&action, request, resend).await?;
		R::parse_response(&response)
	}

	/// Count messages in a channel by paginating backwards, up to 10 000.
	pub async fn count_messages(
		&self,
		channel_id: Id<ChannelMarker>,
	) -> Result<usize> {
		let mut count = 0;
		let mut before = None;
		for _ in 0..100 {
			let mut request = GetChannelMessages::new(channel_id).limit(100);
			if let Some(before) = before {
				request = request.before(before);
			}
			let messages = self.send(request).await?;
			count += messages.len();
			before = messages.last().map(|message| message.id);
			if messages.len() < 100 {
				break;
			}
		}
		count.xok()
	}

	/// The very first message ever sent in a channel, `None` for an empty one.
	pub async fn get_first_message(
		&self,
		channel_id: Id<ChannelMarker>,
	) -> Result<Option<Message>> {
		self.send(
			GetChannelMessages::new(channel_id)
				.after(Id::new(1))
				.limit(1),
		)
		.await?
		.into_iter()
		.next()
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Arc;

	/// No more than 50 requests start in one second.
	#[beet::test]
	async fn keeps_the_global_rate_limit() {
		let api = ApiClient::new(
			"discord",
			DiscordHttpClient::base().unwrap(),
			Arc::new(NoAuth),
			DiscordReader,
		)
		.with_transport(Arc::new(|_| Box::pin(async { Response::ok().xok() })));
		let http = DiscordHttpClient::new(api);
		let start = Instant::now();
		for _ in 0..51 {
			http.send(CreateTypingTrigger::new(Id::new(1)))
				.await
				.unwrap();
		}
		(start.elapsed() >= Duration::from_millis(900)).xpect_true();
	}
}
