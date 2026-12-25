//! Asking a vendor to post to us, and keeping it so.
use super::feed_rows::*;
use crate::prelude::*;
use beet::prelude::*;

impl ProductHook {
	/// How long after a refusal the vendor is asked again.
	const RETRIED: Duration = Duration::from_secs(60 * 60);
	/// How often what is heard is recorded, a busy hook being heard often.
	const HEARD: Duration = Duration::from_secs(60);

	/// The address of this hook at `base`, the runtime's public one.
	pub fn url(&self, base: Url) -> Url {
		base.push("changes").push("hook").push(self.hook.id())
	}

	/// Where it stands, `None` where it was never registered.
	pub async fn registration(&self) -> Result<Option<HookRegistration>> {
		let (tables, key) = self.row().await?;
		FeedRows::registration_of(&tables, &key).await
	}

	/// Have the vendor post to this hook at `base`, in place of any address it
	/// was given before.
	///
	/// # Errors
	/// Errors where the vendor refuses, or has no call for it and names the
	/// page to paste the address into. Either way the address is kept, some
	/// signatures covering it.
	pub async fn register(&self, base: Url) -> Result<HookRegistration> {
		let url = self.url(base);
		let before = self.registration().await?;
		// 1. a secret of ours, for a vendor that lets us choose one
		if let Err(err) = self.mint().await {
			warn!("no secret could be kept for {self:?}: {err}");
		}
		// 2. the new address, then no longer the old
		let registration = self.ask(url.clone(), before.clone()).await;
		let Some(before) =
			before.filter(|before| before.stands && before.url != url)
		else {
			return registration;
		};
		self.hook.unregister(before.url.clone()).await?;
		// 3. a vendor that takes one address at a time now has room
		match registration {
			Ok(registration) => registration.xok(),
			Err(_) => self.ask(url, Some(before)).await,
		}
	}

	/// Have the vendor post here no more, false where it did not.
	pub async fn unregister(&self) -> Result<bool> {
		let Some(registration) = self.registration().await? else {
			return Ok(false);
		};
		if registration.stands {
			self.hook.unregister(registration.url).await?;
		}
		let (tables, key) = self.row().await?;
		FeedRows::remove_registration(&tables, &key).await?;
		// polling goes on at once where the hook had stopped it
		for feed in &self.feeds {
			feed.wake();
		}
		Ok(true)
	}

	/// Renew the registration before it lapses, and check one that has gone
	/// quiet where its vendor answers no poll beside it.
	pub async fn keep(&self) -> Result {
		let Some(registration) = self.registration().await? else {
			return OK;
		};
		let now = Timestamp::now();
		if self.is_due(&registration, now) {
			self.ask(registration.url.clone(), Some(registration))
				.await?;
			return OK;
		}
		if self.is_quiet(&registration, now) {
			return self.check(registration).await;
		}
		OK
	}

	/// Record that a delivery came.
	pub(super) async fn heard(
		&self,
		registration: Option<HookRegistration>,
	) -> Result {
		let Some(mut registration) = registration else {
			return OK;
		};
		let now = Timestamp::now();
		if registration
			.last_delivery
			.is_some_and(|last| Self::since(last, now) < Self::HEARD)
		{
			return OK;
		}
		registration.last_delivery = Some(now);
		self.put(registration).await
	}

	/// Ask the vendor to hold `url`, and keep what came of it.
	async fn ask(
		&self,
		url: Url,
		before: Option<HookRegistration>,
	) -> Result<HookRegistration> {
		let asked = Timestamp::now();
		let answer = self.hook.register(url.clone(), self.minted.clone()).await;
		let registration = HookRegistration {
			key: self.row().await?.1,
			url,
			stands: answer.is_ok(),
			asked,
			lapses: match &answer {
				Ok(lapses) => *lapses,
				Err(_) => before.as_ref().and_then(|before| before.lapses),
			},
			last_delivery: before.and_then(|before| before.last_delivery),
			error: answer.as_ref().err().map(ToString::to_string),
		};
		self.put(registration.clone()).await?;
		answer.map(|_| registration)
	}

	/// Stop the hook, read what waits by polling, and start it again, so an
	/// address that no longer reaches us loses nothing.
	async fn check(&self, registration: HookRegistration) -> Result {
		self.hook.unregister(registration.url.clone()).await?;
		self.put(HookRegistration {
			stands: false,
			asked: Timestamp::now(),
			..registration.clone()
		})
		.await?;
		let mut result = OK;
		for feed in &self.feeds {
			if let Err(err) = feed.pass().await {
				result = Err(err);
			}
		}
		// whatever a poll came to, or nothing would arrive at all
		self.ask(registration.url.clone(), Some(registration))
			.await?;
		result
	}

	/// Whether the vendor must be asked again: with a quarter of its time
	/// left, or an hour after it refused.
	fn is_due(&self, registration: &HookRegistration, now: Timestamp) -> bool {
		if !registration.stands {
			// one that never stood is left alone where polling goes on
			let wanted = registration.lapses.is_some()
				|| self.feeds.iter().any(ChangeFeed::yields_to_hook);
			return wanted
				&& Self::since(registration.asked, now) > Self::RETRIED;
		}
		registration.lapses.is_some_and(|lapses| {
			Self::since(now, lapses)
				< Self::since(registration.asked, lapses) / 4
		})
	}

	/// Whether nothing came for half of what the vendor keeps, no poll having
	/// been answered meanwhile.
	fn is_quiet(
		&self,
		registration: &HookRegistration,
		now: Timestamp,
	) -> bool {
		let heard = registration
			.last_delivery
			.unwrap_or(registration.asked)
			.max(registration.asked);
		registration.stands
			&& self
				.feeds
				.iter()
				.filter(|feed| feed.yields_to_hook())
				.filter_map(|feed| feed.provider()?.retention())
				.any(|retention| Self::since(heard, now) > retention / 2)
	}

	fn since(from: Timestamp, to: Timestamp) -> Duration {
		Duration::from_millis((to.millis() - from.millis()).max(0) as u64)
	}

	async fn mint(&self) -> Result {
		self.minted
			.store()
			.ensure(
				self.minted.secret(),
				Some("what a vendor signs its webhook with"),
				SecretRoll::Remint,
				async || {
					SecretValue::generate(
						"webhook",
						SecretValue::GENERATED_LENGTH,
					)
				},
			)
			.await?;
		OK
	}

	async fn put(&self, registration: HookRegistration) -> Result {
		let (tables, _) = self.row().await?;
		FeedRows::put_registration(&tables, registration).await
	}

	/// The tables its row is in, and the row's key.
	async fn row(&self) -> Result<(TableStore, SmolStr)> {
		let feed = self.feeds.first().ok_or_else(|| {
			let resources = self
				.hook
				.resources()
				.iter()
				.map(|resource| format!("`{resource}`"))
				.collect::<Vec<_>>();
			bevyhow!(
				"a hook of {} would tell nobody anything: have its tag watch \
				 one of {}",
				self.hook.id(),
				resources.join(", ")
			)
		})?;
		(
			feed.tables().await?,
			FeedRows::hook_key(feed.product(), feed.account()),
		)
			.xok()
	}
}

#[cfg(test)]
pub(super) mod test {
	use super::super::feed::test::*;
	use super::*;
	use beet::exports::bytes::Bytes;
	use std::sync::Arc;
	use std::sync::Mutex;

	/// A vendor sending a shared token, and what it was asked.
	#[derive(Clone, Default)]
	pub struct ScriptedHook {
		pub asked: Arc<Mutex<Vec<String>>>,
		pub lapses: Option<Timestamp>,
		pub refuses: bool,
		pub unproven: bool,
		/// The address held by a vendor that takes one at a time, `None` for
		/// one that takes any number.
		pub held: Option<Arc<Mutex<Option<Url>>>>,
	}

	impl ProductProvider for ScriptedHook {
		fn id(&self) -> &'static str { "shop" }
		fn describe(&self) -> String { "shop hook (test)".into() }
	}

	impl ChangeHook for ScriptedHook {
		fn resources(&self) -> Vec<SmolStr> { vec!["orders".into()] }
		fn proof(&self, minted: StoredSecret) -> HookProof {
			match self.unproven {
				true => HookProof::Unproven,
				false => HookProof::Token {
					field: HookField::header("x-token"),
					secret: minted,
				},
			}
		}
		/// The body is the item, after a `:` where it says of which scope, and
		/// none at all another tenant's.
		fn read(&self, _: RequestParts, body: Bytes) -> Reply<HookDelivery> {
			Box::pin(async move {
				match core::str::from_utf8(&body)? {
					"hello" => HookDelivery::Answer(Response::ok_text(
						"hello yourself",
					)),
					"wake" => HookDelivery::Wake,
					"" => HookDelivery::Changes(Vec::new()),
					item => {
						let changed = |item: &str| {
							vec![Change::changed("orders", item, 1)]
						};
						match item.split_once(':') {
							Some((scope, item)) => HookDelivery::Within {
								scope: scope.into(),
								changes: changed(item),
							},
							None => HookDelivery::Changes(changed(item)),
						}
					}
				}
				.xok()
			})
		}
		fn register(
			&self,
			url: Url,
			_: StoredSecret,
		) -> Reply<Option<Timestamp>> {
			self.asked.lock().unwrap().push(format!("register {url}"));
			let mut refuses = self.refuses;
			if let Some(held) = &self.held {
				let held = &mut *held.lock().unwrap();
				refuses |= held.get_or_insert(url.clone()) != &url;
			}
			let lapses = self.lapses;
			Box::pin(async move {
				match refuses {
					true => bevybail!("no more than one"),
					false => lapses.xok(),
				}
			})
		}
		fn unregister(&self, url: Url) -> Reply {
			self.asked.lock().unwrap().push(format!("unregister {url}"));
			if let Some(held) = &self.held {
				held.lock().unwrap().take_if(|held| *held == url);
			}
			Box::pin(async { OK })
		}
	}

	pub fn product_hook(hook: ScriptedHook, feed: ChangeFeed) -> ProductHook {
		ProductHook {
			hook: Arc::new(hook),
			minted: StoredSecret::new(
				SecretStore::new(MemorySecretStore::default()),
				SecretRef::new("SHOP_HOOK"),
			),
			feeds: vec![feed],
		}
	}

	fn base(host: &str) -> Url {
		Url::parse(format!("https://{host}.example.com")).unwrap()
	}

	/// A second address takes the first's place, and the secret stays.
	#[beet::test]
	async fn registers_in_place_of_the_last() {
		let (_world, tag) = tag();
		let vendor = ScriptedHook::default();
		let hook =
			product_hook(vendor.clone(), feed(&tag, &default(), &tables()));
		hook.registration().await.unwrap().xpect_none();
		hook.register(base("one"))
			.await
			.unwrap()
			.stands
			.xpect_true();
		let minted = hook.minted.get().await.unwrap().unwrap();
		hook.register(base("two")).await.unwrap();
		hook.minted
			.get()
			.await
			.unwrap()
			.unwrap()
			.expose()
			.xpect_eq(minted.expose());
		hook.unregister().await.unwrap().xpect_true();
		hook.unregister().await.unwrap().xpect_false();
		vendor.asked.lock().unwrap().clone().xpect_eq(vec![
			"register https://one.example.com/changes/hook/shop",
			"register https://two.example.com/changes/hook/shop",
			"unregister https://one.example.com/changes/hook/shop",
			"unregister https://two.example.com/changes/hook/shop",
		]);
	}

	/// Where a vendor takes one address at a time, the first makes room.
	#[beet::test]
	async fn moves_where_one_is_held() {
		let (_world, tag) = tag();
		let vendor = ScriptedHook {
			held: Some(default()),
			..default()
		};
		let hook =
			product_hook(vendor.clone(), feed(&tag, &default(), &tables()));
		hook.register(base("one")).await.unwrap();
		let moved = hook.register(base("two")).await.unwrap();
		moved.stands.xpect_true();
		moved.error.xpect_none();
		vendor
			.held
			.unwrap()
			.lock()
			.unwrap()
			.clone()
			.xpect_eq(Some(moved.url));
	}

	#[beet::test]
	async fn renews_before_it_lapses() {
		let (_world, tag) = tag();
		let now = Timestamp::now().millis();
		let vendor = ScriptedHook {
			lapses: Some(Timestamp::from_millis(now + 1000 * 60 * 60)),
			..default()
		};
		let hook =
			product_hook(vendor.clone(), feed(&tag, &default(), &tables()));
		let registration = hook.register(base("one")).await.unwrap();
		hook.keep().await.unwrap();
		vendor.asked.lock().unwrap().len().xpect_eq(1);
		// asked long ago, it has little of its time left
		hook.put(HookRegistration {
			asked: Timestamp::from_millis(now - 1000 * 60 * 60 * 24),
			..registration
		})
		.await
		.unwrap();
		hook.keep().await.unwrap();
		vendor.asked.lock().unwrap().len().xpect_eq(2);
	}

	/// One refused says so, stands no more, and so stops no poll.
	#[beet::test]
	async fn a_refusal_is_shown() {
		let (_world, tag) = tag();
		let script = ScriptedFeed::default();
		script.with(|script| script.yields_to_hook = true);
		script.then(&[("a", 1)], "1");
		let feed = feed(&tag, &script, &tables());
		let hook = product_hook(ScriptedHook::default(), feed.clone());
		// while it stands, its vendor is not polled
		hook.register(base("one")).await.unwrap();
		feed.pass().await.unwrap().landed.xpect_eq(0);
		let hook = product_hook(
			ScriptedHook {
				refuses: true,
				..default()
			},
			feed.clone(),
		);
		hook.register(base("one")).await.unwrap_err();
		hook.registration()
			.await
			.unwrap()
			.unwrap()
			.error
			.unwrap()
			.as_str()
			.xpect_contains("no more than one");
		feed.pass().await.unwrap().landed.xpect_eq(1);
	}
}
