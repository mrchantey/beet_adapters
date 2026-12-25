//! [`FeedsHook`], WebSub: a feed's hub telling of what is new in it.
use crate::feed::*;
use crate::prelude::*;
use crate::source::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Has the hub each feed names tell when it changes
/// ([WebSub](https://www.w3.org/TR/websub/)), which wakes the feeds here to
/// read it. One that names none is only polled.
#[derive(Clone)]
pub(crate) struct FeedsHook {
	sources: Arc<Vec<FeedSource>>,
}

impl FeedsHook {
	/// How long a subscription is asked for, ten days being what a hub is
	/// advised to give (8.2).
	const LEASE: Duration = Duration::from_secs(10 * 24 * 60 * 60);
	/// The longest challenge that is said back (8.2).
	const LONGEST_CHALLENGE: usize = 1024;
	/// The most times a hub may send a subscription on.
	const MOST_REDIRECTS: usize = 3;

	pub fn new(sources: Vec<FeedSource>) -> Self {
		Self {
			sources: Arc::new(sources),
		}
	}

	/// Ask the hub of each feed that names one, answering how many did.
	///
	/// A secret address is given to no hub, a hub being told every address it
	/// tells of.
	///
	/// # Errors
	/// Errors where every hub asked refused, or no feed could be read.
	async fn ask_hubs(
		&self,
		url: &Url,
		minted: &StoredSecret,
	) -> Result<usize> {
		let mut asked = 0;
		let mut failed = None;
		for source in self.sources.iter() {
			if let FeedAddress::Secret(_) = source.address {
				continue;
			}
			match self.ask_hub(source, url, minted).await {
				Ok(true) => asked += 1,
				Ok(false) => {}
				Err(err) => {
					warn!("the hub of `{}` was not asked: {err}", source.name);
					failed = Some(err);
				}
			}
		}
		match failed {
			Some(err) if asked == 0 => Err(err),
			_ => asked.xok(),
		}
	}

	/// Ask the hub of one feed (5.1), false where it names none.
	async fn ask_hub(
		&self,
		source: &FeedSource,
		url: &Url,
		minted: &StoredSecret,
	) -> Result<bool> {
		let document = source.read().await?.document;
		let (Some(hub), Some(topic)) = (&document.hub, &document.topic) else {
			return false.xok();
		};
		// one advertised by http is asked over https all the same (8.2)
		let mut hub = Url::parse(hub)?;
		if *hub.scheme() == Scheme::Http {
			hub = hub.with_scheme(Scheme::Https);
		}
		let secret = HubProof::secret(minted).await?;
		let callback = url
			.clone()
			.with_param(HubProof::KEY, HubProof::key(&secret, topic));
		let form = Request::get("")
			.with_param("hub.callback", &callback.to_string())
			.with_param("hub.mode", "subscribe")
			.with_param("hub.topic", topic)
			.with_param("hub.lease_seconds", &Self::LEASE.as_secs().to_string())
			.with_param("hub.secret", secret.expose());
		for _ in 0..=Self::MOST_REDIRECTS {
			// the secret is only sent over https (5.1), and to no machine of
			// this one's network, a publisher being who chose the address
			if !hub.scheme().is_secure() || FeedTarget::is_inner(&hub) {
				return Err(source.error(
					ApiFailureKind::Invalid,
					"its hub is at no public https address",
				));
			}
			let mut request = Request::post("")
				.with_header_raw(
					"content-type",
					"application/x-www-form-urlencoded",
				)
				.with_body(form.query_string());
			request.extensions.insert(FeedAddress::Public(hub.clone()));
			// a subscription asked for again takes the place of the last (5.1)
			let answer = source
				.api
				.send(
					&format!("subscribe at the hub of `{}`", source.name),
					request,
					Resend::Safe,
				)
				.await?;
			match answer.status().as_u16() {
				200..=299 => return true.xok(),
				// asked again where it sends on to (5.1.2)
				307 | 308 => {
					hub = answer
						.headers()
						.first_raw("location")
						.and_then(|location| {
							FeedTarget::redirected(&hub, location)
						})
						.ok_or_else(|| {
							source.error(
								ApiFailureKind::Invalid,
								"its hub sends on to no public https address",
							)
						})?;
				}
				_ => break,
			}
		}
		Err(source.error(
			ApiFailureKind::Invalid,
			"its hub did not take the subscription",
		))
	}
}

impl ProductProvider for FeedsHook {
	fn id(&self) -> &'static str { Feeds::ID }
	fn describe(&self) -> String { "the hubs of feeds".into() }
}

impl ChangeHook for FeedsHook {
	fn resources(&self) -> Vec<SmolStr> { vec![FeedItems::RESOURCE.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(HubProof { minted }))
	}

	fn read(&self, parts: RequestParts, _: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move {
			if !HubProof::is_question(&parts) {
				// a delivery holds a feed that may lack items sent before
				// (7), and tells of none that the feed does not
				return HookDelivery::Wake.xok();
			}
			if parts.get_param("hub.mode") == Some("denied") {
				warn!(
					"a hub will not tell of {}: {}",
					parts.get_param("hub.topic").unwrap_or("a feed"),
					parts.get_param("hub.reason").unwrap_or("it says no more")
				);
				return HookDelivery::Answer(Response::ok()).xok();
			}
			// only a subscription is ever asked for, so no other end is
			// agreed to (5.3.1)
			if parts.get_param("hub.mode") != Some("subscribe") {
				return HookDelivery::Answer(Response::not_found()).xok();
			}
			// said back as nothing a browser would run (5.3.1, 8.2)
			let challenge = parts.get_param("hub.challenge").filter(|said| {
				!said.is_empty()
					&& said.len() <= Self::LONGEST_CHALLENGE
					&& said.chars().all(|ch| ch.is_ascii_graphic())
			});
			let Some(challenge) = challenge else {
				return HookDelivery::Answer(Response::not_found()).xok();
			};
			let mut answer = Response::ok_body(
				challenge.to_string(),
				MediaType::Other("application/octet-stream".into()),
			);
			answer
				.headers_mut()
				.set_raw("x-content-type-options", "nosniff");
			HookDelivery::Answer(answer).xok()
		})
	}

	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let this = self.clone();
		Box::pin(async move {
			let asked = Timestamp::now();
			let hubs = this.ask_hubs(&url, &minted).await?;
			if hubs == 0 {
				bevybail!(
					"none of these feeds names a hub to tell of it, so they \
					 are only polled"
				);
			}
			(asked + Self::LEASE).xsome().xok()
		})
	}

	fn unregister(&self, _: Url) -> Reply {
		// a hub wants the callback whole to end a subscription, and its key is
		// made of a secret not given here. Never renewed, it ends with its
		// lease, a delivery until then only waking the feeds
		Box::pin(async { OK })
	}
}

/// That a request is from a hub that was asked to tell of a feed.
struct HubProof {
	minted: StoredSecret,
}

impl HubProof {
	/// Where the callback holds its key, which a hub keeps as it is (5.1.1).
	const KEY: &'static str = "key";
	const SIGNATURE: &'static str = "x-hub-signature";

	/// Whether a hub asks if it was meant, or says it will not, rather than
	/// delivers (5.2, 5.3).
	fn is_question(parts: &RequestParts) -> bool {
		*parts.method() == HttpMethod::Get
	}

	async fn secret(minted: &StoredSecret) -> Result<SecretValue> {
		minted
			.get()
			.await?
			.filter(|secret| !secret.expose().is_empty())
			.ok_or_else(|| {
				bevyhow!(
					"no secret at {}, so no hub can be proven",
					minted.describe()
				)
			})
	}

	/// What tells a callback given for `topic` from one made up.
	fn key(secret: &SecretValue, topic: &str) -> String {
		HmacSha256::sign(
			secret.expose().as_bytes(),
			format!("websub {topic}").as_bytes(),
		)
		.xmap(|mac| digest_ext::to_hex(&mac))
	}
}

impl HookVerifier for HubProof {
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool> {
		let minted = self.minted.clone();
		Box::pin(async move {
			// 1. a question, about a topic this runtime asked for
			if Self::is_question(&parts) {
				let secret = Self::secret(&minted).await?;
				let (Some(key), Some(topic)) =
					(parts.get_param(Self::KEY), parts.get_param("hub.topic"))
				else {
					return false.xok();
				};
				return digest_ext::constant_time_eq(
					key.as_bytes(),
					Self::key(&secret, topic).as_bytes(),
				)
				.xok();
			}
			// 2. a delivery, by the algorithm its hub says it signed with (7.1)
			for (name, algorithm) in [
				("sha256", HookAlgorithm::HmacSha256),
				// what most hubs still sign with (7.1.1)
				("sha1", HookAlgorithm::HmacSha1),
			] {
				let proof = HookProof::Signed(HookSignature {
					secret: minted.clone(),
					algorithm,
					encoding: HookEncoding::Hex,
					signature: HookField::part(Self::SIGNATURE, name),
					timestamp: None,
					covers: vec![HookPiece::Body],
				});
				let trust = proof.check(&parts, &body, "", arrived).await?;
				if trust == HookTrust::Proven {
					return true.xok();
				}
			}
			false.xok()
		})
	}
}
