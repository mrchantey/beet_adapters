//! [`ChangeChecks`], the suite of a feed and of a hook.
use super::*;
use crate::prelude::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;

/// Checks a product's feed, through [`ChangeFeed`], and its hook, through
/// [`ProductHook`].
///
/// What [`ChangeFeed`] does whichever the vendor, ie landing before it
/// acknowledges, is its own tests' to prove. These prove the adapter's half.
pub struct ChangeChecks {
	mock: MockTransport,
}

/// Deliveries as the vendor would send them, to the url the hook is registered
/// at.
pub struct MockDeliveries {
	/// One that is good now, about something watched.
	pub good: Request,
	/// The same signed an hour ago, `None` where the vendor signs no time.
	pub old: Option<Request>,
}

impl ChangeChecks {
	pub fn new(mock: &MockTransport) -> Self { Self { mock: mock.clone() } }

	/// Check a feed, its mock answering
	/// [`MockEvent::Arrives`] of its resource.
	pub async fn feed(&self, feed: &ChangeFeed) -> Result {
		let arrives = || {
			self.mock.happen(MockEvent::Arrives {
				resource: feed.resource(),
			});
		};
		// 1. from now, so nothing that came before
		let began = feed.pass().await?.landed;
		if began != 0 {
			bevybail!("{feed:?} landed {began} changes from before it began");
		}
		// 2. what happens, told once
		arrives();
		let landed = self.lands(feed, 0, "a change").await?;
		let again = feed.pass().await?.landed;
		if again != landed {
			bevybail!("{feed:?} landed a change it had landed before");
		}
		// 3. a reply that will not read, which loses nothing
		arrives();
		self.mock.fail_next(MockFault::Malformed);
		let answer = feed.pass().await;
		self.mock.settle_faults();
		if let Err(err) = &answer
			&& (self.mock.is_credential_in(&err.to_string())
				|| err.to_string().contains(MockTransport::MALFORMED))
		{
			bevybail!("an error of {feed:?} quotes what it must not");
		}
		if answer.is_ok_and(|state| state.landed == landed) {
			bevybail!("{feed:?} passed over a reply that will not read");
		}
		let landed = self
			.lands(feed, landed, "a change after one malformed")
			.await?;
		// 4. a cursor that lapsed, which is never quiet
		arrives();
		let lapsed = MockRefusal::CursorExpired;
		self.mock.fail_next(MockFault::Refuse(lapsed));
		let landed = self
			.lands(feed, landed, "what a lapsed cursor missed")
			.await?;
		self.mock.settle_faults();
		// 5. a change while everything is listed
		arrives();
		let landed = match feed.resync().await {
			Ok(state) => state.landed,
			Err(err) if err.is::<Unsupported>() => landed,
			Err(err) => return Err(err),
		};
		arrives();
		self.lands(feed, landed, "a change after a resync").await?;
		match feed.parked().await?.is_empty() {
			true => OK,
			false => bevybail!("{feed:?} could not read a change of its mock"),
		}
	}

	/// Check a hook: one that is good is taken, and one with a byte changed, an
	/// old time or no proof is refused.
	pub async fn hook(
		&self,
		hook: &ProductHook,
		deliveries: MockDeliveries,
	) -> Result {
		let now = Timestamp::now();
		let (parts, body) = deliveries.good.into_parts();
		let body = body.into_bytes().await?;
		// 1. a good one
		if hook.deliver(&parts, &body, now).await?.is_none() {
			bevybail!("{} refused a good delivery", hook.hook.id());
		}
		let proof = hook.hook.proof(hook.minted.clone());
		if let HookProof::Unproven = proof {
			// proves nothing, so nothing is refused
			return OK;
		}
		// 2. the same with no proof, a body that says the secret back not
		// saying it
		let bare = RequestParts::new(*parts.method(), parts.url().clone());
		let unsaid = match hook.minted.get().await? {
			Some(secret) if !secret.expose().is_empty() => {
				String::from_utf8_lossy(&body)
					.replace(secret.expose(), "")
					.into()
			}
			_ => body.clone(),
		};
		let mut forged = vec![("no proof", bare, unsaid)];
		// 3. with a byte changed, a token covering none of them
		if !matches!(proof, HookProof::Token { .. }) {
			let mut changed = body.to_vec();
			match changed.last_mut() {
				Some(byte) => *byte ^= 1,
				None => changed.push(b' '),
			}
			forged.push(("a byte changed", parts, Bytes::from(changed)));
		}
		// 4. signed long ago
		if let Some(old) = deliveries.old {
			let (parts, body) = old.into_parts();
			let body = body.into_bytes().await?;
			forged.push(("an old time", parts, body));
		}
		for (what, parts, body) in forged {
			if hook.deliver(&parts, &body, now).await?.is_some() {
				bevybail!("{} took a delivery with {what}", hook.hook.id());
			}
		}
		OK
	}

	/// Pass, answering how many have landed, which must be more than `before`.
	async fn lands(
		&self,
		feed: &ChangeFeed,
		before: u64,
		what: &str,
	) -> Result<u64> {
		let landed = feed.pass().await?.landed;
		match landed > before {
			true => landed.xok(),
			false => bevybail!("{feed:?} did not land {what}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Arc;

	const URL: &str = "https://us.example.com/changes/hook/garden";

	/// A hook whose vendor signs the time and the body.
	struct SignedHook {
		/// Whether it checks what it is sent.
		checks: bool,
	}

	impl ProductProvider for SignedHook {
		fn id(&self) -> &'static str { "garden" }
		fn describe(&self) -> String { "garden hook (test)".into() }
	}

	impl ChangeHook for SignedHook {
		fn resources(&self) -> Vec<SmolStr> { vec!["tasks".into()] }
		fn proof(&self, minted: StoredSecret) -> HookProof {
			HookProof::Signed(HookSignature {
				secret: minted,
				algorithm: HookAlgorithm::HmacSha256,
				encoding: HookEncoding::Hex,
				signature: HookField::part("x-garden", "v1"),
				timestamp: Some(HookTime {
					field: HookField::part("x-garden", "t"),
					millis: false,
					within: HookTime::WITHIN,
				}),
				covers: match self.checks {
					true => vec![HookPiece::Timestamp, HookPiece::Body],
					// an adapter that forgot the body
					false => vec![HookPiece::Timestamp],
				},
			})
		}
		fn read(&self, _: RequestParts, _: Bytes) -> Reply<HookDelivery> {
			Box::pin(async { HookDelivery::Wake.xok() })
		}
		fn register(
			&self,
			_: Url,
			_: StoredSecret,
		) -> Reply<Option<Timestamp>> {
			Box::pin(async { None.xok() })
		}
		fn unregister(&self, _: Url) -> Reply { Box::pin(async { OK }) }
	}

	/// Check a hook, its vendor signing the body where `checks`.
	async fn check(checks: bool) -> Result {
		let mut world = AsyncPlugin.into_world();
		let tag = world.spawn_empty().id();
		let feed = ChangeFeed::rows_alone(
			world.resource::<AsyncWorld>().entity(tag),
			"home",
			"garden",
			"tasks",
		)
		.with_tables(TableStore::new(InMemoryTableStore::new()));
		let secret = SecretRef::new("HOOK");
		let hook = ProductHook {
			hook: Arc::new(SignedHook { checks }),
			minted: StoredSecret::new(
				SecretStore::new(
					MemorySecretStore::default()
						.with_value(&secret, &"key".into()),
				),
				secret,
			),
			feeds: vec![feed],
		};
		let sign = |secs: i64| {
			let body = match checks {
				true => "watered",
				false => "",
			};
			let mac =
				HmacSha256::sign(b"key", format!("{secs}{body}").as_bytes());
			let field = format!("t={secs},v1={}", digest_ext::to_hex(&mac));
			Request::post(URL)
				.with_header_raw("x-garden", &field)
				.with_body("watered")
		};
		let now = Timestamp::now().millis() / 1_000;
		let mock = MockTransport::new(Silent);
		ChangeChecks::new(&mock)
			.hook(&hook, MockDeliveries {
				good: sign(now),
				old: Some(sign(now - 3_600)),
			})
			.await
	}

	/// A vendor nobody asks.
	struct Silent;

	impl VendorMock for Silent {
		fn install(&self, _: &mut App) {}
		fn answer(&self, _: Request) -> SendBoxedFuture<Result<Response>> {
			Box::pin(async { Response::not_found().xok() })
		}
		fn refuse(&self, _: &Request, _: MockRefusal) -> Option<Response> {
			None
		}
		fn happen(&self, _: MockEvent) {}
	}

	#[beet::test]
	async fn finds_a_hook_that_checks_too_little() {
		check(true).await.unwrap();
		check(false)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("a byte changed");
	}
}
