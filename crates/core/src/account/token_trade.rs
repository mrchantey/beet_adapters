//! [`TokenTrade`], a token a vendor gives by a call of its own.
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;

/// How a key or a login is traded for a token by a call that is no part of
/// OAuth, ie a staff member's name and password at Mindbody.
///
/// It is traded on first use, again as the token lapses or is refused, and held
/// by this process alone.
pub trait TokenTrade: 'static + Send + Sync {
	/// Ask for a token by `api`, which is the vendor's own and signs nothing.
	fn trade(&self, api: ApiClient) -> Reply<TradedToken>;
	/// `request` carrying `token`, and whatever else proves who sent it.
	fn place(&self, request: Request, token: SecretValue) -> Reply<Request>;
}

/// What a [`TokenTrade`] was answered.
#[derive(Clone)]
pub struct TradedToken {
	pub token: SecretValue,
	/// When it is good no more.
	pub lapses: Timestamp,
}

/// The [`RequestAuth`] over a [`TokenTrade`]. Every clone shares one token.
#[derive(Clone)]
pub(crate) struct TradedAuth {
	trade: Arc<dyn TokenTrade>,
	api: ApiClient,
	held: Arc<async_lock::Mutex<Option<HeldToken>>>,
}

struct HeldToken {
	traded: TradedToken,
	since: Timestamp,
}

impl TradedAuth {
	/// How long after a trade a refused token is taken for one sent before it.
	const TRADED_LATELY: Duration = Duration::from_secs(10);
	/// How long before it lapses a token is traded again.
	const MARGIN: Duration = Duration::from_secs(60);

	pub fn new(trade: Arc<dyn TokenTrade>, api: ApiClient) -> Self {
		Self {
			trade,
			api,
			held: default(),
		}
	}

	/// The token held, or a new one where there is none good. Whoever asks
	/// meanwhile waits for the same.
	async fn fresh(&self, refused: bool) -> Result<SecretValue> {
		let mut held = self.held.lock().await;
		let now = Timestamp::now();
		if let Some(held) = held.as_ref()
			&& now + Self::MARGIN < held.traded.lapses
			&& (!refused || now < held.since + Self::TRADED_LATELY)
		{
			return held.traded.token.clone().xok();
		}
		let traded = self.trade.trade(self.api.clone()).await?;
		let token = traded.token.clone();
		*held = Some(HeldToken { traded, since: now });
		token.xok()
	}
}

impl RequestAuth for TradedAuth {
	fn authorize(&self, request: Request) -> SendBoxedFuture<Result<Request>> {
		let this = self.clone();
		Box::pin(async move {
			let token = this.fresh(false).await?;
			this.trade.place(request, token).await
		})
	}

	fn recover(&self, _: &AuthFailure) -> SendBoxedFuture<Result<bool>> {
		let this = self.clone();
		Box::pin(async move {
			this.fresh(true).await?;
			true.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	/// A vendor answering `token-1`, then `token-2`, each good for `lasts`.
	struct DoorTrade {
		lasts: Duration,
	}

	impl TokenTrade for DoorTrade {
		fn trade(&self, api: ApiClient) -> Reply<TradedToken> {
			let lasts = self.lasts;
			Box::pin(async move {
				let token = api
					.send("knock", Request::post("knock"), Resend::Safe)
					.await?
					.json::<String>()?;
				TradedToken {
					token: token.as_str().into(),
					lapses: Timestamp::now() + lasts,
				}
				.xok()
			})
		}
		fn place(
			&self,
			request: Request,
			token: SecretValue,
		) -> Reply<Request> {
			Box::pin(async move {
				request.with_header_raw("x-door", token.expose()).xok()
			})
		}
	}

	fn auth(lasts: Duration) -> TradedAuth {
		let count = Arc::new(AtomicUsize::new(0));
		let transport: ApiTransport = Arc::new(move |request| {
			let nth = count.fetch_add(1, Ordering::Relaxed) + 1;
			Box::pin(async move {
				request.headers().first_raw("x-door").xpect_none();
				Response::with_json(&format!("token-{nth}"))
			})
		});
		let api = ApiClient::new(
			"door",
			Url::parse("https://door.example.com").unwrap(),
			Arc::new(NoAuth),
			StatusReader,
		)
		.with_transport(transport);
		TradedAuth::new(Arc::new(DoorTrade { lasts }), api)
	}

	async fn sent(auth: &TradedAuth) -> String {
		auth.authorize(Request::get("https://door.example.com/room"))
			.await
			.unwrap()
			.headers()
			.first_raw("x-door")
			.unwrap()
			.to_string()
	}

	#[beet::test]
	async fn holds_one_until_it_lapses() {
		let lasting = auth(Duration::from_secs(3600));
		sent(&lasting).await.xpect_eq("token-1");
		sent(&lasting.clone()).await.xpect_eq("token-1");
		let lapsing = auth(Duration::from_secs(1));
		sent(&lapsing).await.xpect_eq("token-1");
		sent(&lapsing).await.xpect_eq("token-2");
	}

	/// One refused is traded again, unless it was given after that was sent.
	#[beet::test]
	async fn trades_a_refused_one() {
		let auth = auth(Duration::from_secs(3600));
		let refusal = AuthFailure {
			status: StatusCode::UNAUTHORIZED,
			code: default(),
			message: default(),
			headers: default(),
		};
		sent(&auth).await.xpect_eq("token-1");
		auth.recover(&refusal).await.unwrap().xpect_true();
		sent(&auth).await.xpect_eq("token-1");
		if let Some(held) = auth.held.lock().await.as_mut() {
			held.since = Timestamp::from_secs(0);
		}
		auth.recover(&refusal).await.unwrap().xpect_true();
		sent(&auth).await.xpect_eq("token-2");
	}
}
