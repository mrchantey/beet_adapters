//! [`GoogleChannel`], how Calendar and Drive tell of a change.
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Notification channels, each telling one address that one resource changed
/// and nothing of what
/// ([Push notifications](https://developers.google.com/workspace/calendar/api/guides/push)).
///
/// A channel is ended by its id and by that of its resource, which only
/// watching tells. Nothing keeps either, so an id is made of what it watches,
/// the address and the day, and ending those of an address asks for each it may
/// have.
#[derive(Clone)]
pub(crate) struct GoogleChannel {
	pub api: ApiClient,
	/// The method that ends one, ie `calendar/v3/channels/stop`.
	pub stop: Url,
	/// The methods that watch, ie `calendar/v3/calendars/primary/events/watch`.
	pub watch: Vec<Url>,
	/// The method that says where changes are read from as of now, for one that
	/// watches from there, ie `drive/v3/changes/startPageToken`.
	pub start: Option<Url>,
}

/// Where changes are read from as of now.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChannelStart {
	start_page_token: SmolStr,
}

/// `Channel`, as watching answers it.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenedChannel {
	resource_id: SmolStr,
	/// Epoch milliseconds.
	expiration: Option<ChannelMillis>,
}

/// A string by the discovery document, and a number in the examples of
/// [Calendar's guide](https://developers.google.com/workspace/calendar/api/guides/push).
#[derive(Deserialize)]
#[serde(untagged)]
enum ChannelMillis {
	Text(SmolStr),
	Number(i64),
}

impl ChannelMillis {
	fn time(&self) -> Option<Timestamp> {
		match self {
			Self::Text(millis) => millis.parse().ok(),
			Self::Number(millis) => Some(*millis),
		}
		.map(Timestamp::from_millis)
	}
}

impl GoogleChannel {
	/// How many days one is asked to last, as long as a calendar's does by
	/// default.
	const DAYS: i64 = 7;
	const DAY: Duration = Duration::from_secs(24 * 60 * 60);
	/// The header holding the token a channel was opened with.
	const TOKEN: &'static str = "x-goog-channel-token";
	const STATE: &'static str = "x-goog-resource-state";
	/// How often one address may be registered in a day.
	const A_DAY: usize = 4;

	/// Sent back whole in a header.
	pub fn proof(minted: StoredSecret) -> HookProof {
		HookProof::Token {
			field: HookField::header(Self::TOKEN),
			secret: minted,
		}
	}

	/// The first of a channel says only that it opened.
	pub fn read(parts: &RequestParts, _body: &Bytes) -> HookDelivery {
		match parts.headers.first_raw(Self::STATE) {
			Some("sync") => HookDelivery::Changes(Vec::new()),
			_ => HookDelivery::Wake,
		}
	}

	/// Open a channel to `url` for each resource, answering when the first of
	/// them lapses.
	pub async fn open(
		&self,
		url: &Url,
		minted: StoredSecret,
	) -> Result<Option<Timestamp>> {
		let token = minted
			.get()
			.await?
			.ok_or_else(|| bevyhow!("a channel is opened with its secret"))?;
		let mut lapses = None::<Timestamp>;
		for watch in &self.watch {
			let opened = self.open_one(watch, url, token.expose()).await?;
			let lapse = opened.expiration.and_then(|millis| millis.time());
			lapses = lapses.into_iter().chain(lapse).min();
		}
		lapses.xok()
	}

	/// The first id of today's that is free, one registered twice in a day being
	/// two channels until the older lapses.
	async fn open_one(
		&self,
		watch: &Url,
		url: &Url,
		token: &str,
	) -> Result<OpenedChannel> {
		let today = Self::today();
		let mut tries = 0;
		loop {
			let id = Self::id(watch, url, today, tries);
			tries += 1;
			match self.watch(watch, &id, url, token).await {
				Err(err) if tries < Self::A_DAY && Self::is_taken(&err) => {}
				opened => return opened,
			}
		}
	}

	/// End every channel to `url`, asking of each day one may be left from.
	pub async fn close(&self, url: &Url) -> Result {
		for watch in &self.watch {
			// 1. what its resource goes by, from one opened to be ended
			let id = CallToken::mint().vendor_key().to_string();
			let opened = self.watch(watch, &id, url, &id).await?;
			self.stop(&id, &opened.resource_id).await?;
			// 2. each there may be
			let today = Self::today();
			for day in today - Self::DAYS..=today {
				for one in 0..Self::A_DAY {
					let id = Self::id(watch, url, day, one);
					if !self.stop(&id, &opened.resource_id).await? {
						break;
					}
				}
			}
		}
		OK
	}

	async fn watch(
		&self,
		watch: &Url,
		id: &str,
		url: &Url,
		token: &str,
	) -> Result<OpenedChannel> {
		// 1. where to watch from
		let mut watch = watch.clone();
		if let Some(start) = &self.start {
			let start = self
				.api
				.send(
					"start watching",
					Request::get(start.clone()),
					Resend::Safe,
				)
				.await?
				.json::<ChannelStart>()?;
			watch = watch.with_param("pageToken", start.start_page_token);
		}
		// 2. watch
		let lapses = Timestamp::now() + Self::DAY * Self::DAYS as u32;
		let request =
			Request::post(watch).with_json_body(&serde_json::json!({
				"id": id,
				"type": "web_hook",
				"address": url.to_string(),
				"token": token,
				"expiration": lapses.millis().to_string(),
			}))?;
		self.api
			.send("watch", request, Resend::Once {
				look: "register it again",
			})
			.await?
			.json::<OpenedChannel>()
	}

	/// Whether there was one to stop.
	async fn stop(&self, id: &str, resource: &str) -> Result<bool> {
		let request = Request::post(self.stop.clone()).with_json_body(
			&serde_json::json!({ "id": id, "resourceId": resource }),
		)?;
		match self.api.send("stop watching", request, Resend::Safe).await {
			Ok(_) => true.xok(),
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				false.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// By the reason Google gives, which no page of its documentation lists.
	fn is_taken(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.code == "channelIdNotUnique")
	}

	fn id(watch: &Url, url: &Url, day: i64, one: usize) -> String {
		let watched =
			digest_ext::stable_id(format!("{watch} {url}").as_bytes());
		format!("beet-{watched}-{day}-{one}")
	}

	/// Days since 1970.
	fn today() -> i64 {
		Timestamp::now().millis() / Self::DAY.as_millis() as i64
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_when_it_lapses() {
		for expiration in ["\"1426325213000\"", "1426325213000"] {
			serde_json::from_str::<OpenedChannel>(&format!(
				r#"{{ "resourceId": "o3hgv1538sdjfh", "expiration": {expiration} }}"#
			))
			.unwrap()
			.expiration
			.unwrap()
			.time()
			.xpect_eq(Some(Timestamp::from_millis(1_426_325_213_000)));
		}
	}
}
