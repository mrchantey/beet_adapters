//! Sending what landed to the scene's router.
use super::feed_rows::*;
use crate::prelude::*;
use beet::exports::futures_lite::future;
use beet::prelude::*;

impl ChangeFeed {
	/// How many items are sent at once.
	const AT_ONCE: usize = 8;

	/// Send what has landed to `router`, one item's changes in order.
	///
	/// Answers once nothing more can be sent now: what failed waits for its
	/// next try, and what another process claimed is its to send.
	pub async fn dispatch(&self, router: &AsyncEntity) -> Result {
		let rows = self.rows().await?;
		loop {
			let ready = FeedRows::ready(rows.waiting().await?);
			if ready.is_empty() {
				return OK;
			}
			async_ext::try_join_all_bounded(
				Self::AT_ONCE,
				ready.iter().map(|row| self.send(&rows, router, row)),
			)
			.await?;
		}
	}

	/// Answers once there may be more to send: something landed, or a next try
	/// is due.
	pub(super) async fn wait_to_send(&self) -> Result {
		let waiting = self.rows().await?.waiting().await?;
		let next_try = FeedRows::next_try(&waiting);
		future::or(self.landed(), time_ext::sleep(next_try)).await;
		OK
	}

	/// Send one change, then finish it, set its next try or park it.
	async fn send(
		&self,
		rows: &FeedRows,
		router: &AsyncEntity,
		row: &WaitingChange,
	) -> Result {
		let holder = Tid::now();
		if !rows.claim(row, holder).await? {
			return OK;
		}
		let sent = rows
			.claiming(row, holder, self.request(rows, router, &row.change))
			.await;
		match sent {
			Ok(()) => rows.finish(row).await,
			Err(err) => {
				let retry_at = Self::retry_at(row.failures);
				warn!(
					"`changes/{}` failed for `{}`: {err}{}",
					row.change.resource,
					row.change.id,
					match retry_at {
						Some(_) => "",
						None => ", and is parked in `changes/failed`",
					}
				);
				rows.fail(row, &err.to_string(), retry_at).await
			}
		}
	}

	/// When to try again what has already failed `failures` times before this,
	/// `None` once it has been tried for some hours.
	fn retry_at(failures: u32) -> Option<Timestamp> {
		let wait = Backoff::default()
			.with_max_attempts(8)
			.with_min(Duration::from_secs(5))
			.with_max(Duration::from_secs(60 * 60))
			.with_factor(4)
			.iter()
			.nth(failures as usize)?
			.next_attempt?;
		Timestamp::from_millis(
			Timestamp::now().millis() + wait.as_millis() as i64,
		)
		.xsome()
	}

	/// The request `change` becomes, answered. A `404` is a scene that does not
	/// care, or an item gone since.
	async fn request(
		&self,
		rows: &FeedRows,
		router: &AsyncEntity,
		change: &Change,
	) -> Result {
		let arrival = ChangeArrival {
			feed: rows.key().clone(),
			tag: self.tag().id(),
			change: change.clone(),
		};
		// what was said has a request of its own, a `Lost` of posts has not
		let said = match (change.resource.as_str(), &change.body) {
			("posts", Some(_)) => Some(PostArrival::from_change(change)?),
			_ => None,
		};
		let request = match &said {
			Some(said) => self.said_request(said.clone(), arrival).await?,
			None => arrival.into_request()?,
		};
		let response = router.exchange(request).await;
		match response.status() {
			StatusCode::NOT_FOUND => OK,
			// an edit or a deletion is dropped by a route that takes neither
			StatusCode::METHOD_NOT_ALLOWED
				if said.as_ref().is_some_and(|said| {
					!matches!(said.event, PostEvent::Posted(_))
				}) =>
			{
				OK
			}
			status if !status.is_success() => {
				Err(response.into_error().await.into())
			}
			StatusCode::NO_CONTENT => OK,
			_ => match said {
				Some(said) => self.answer(rows, said, change, response).await,
				None => OK,
			},
		}
	}

	/// A post's own request, its files read first through the tag's
	/// [`VendorThreads`].
	async fn said_request(
		&self,
		said: PostArrival,
		arrival: ChangeArrival,
	) -> Result<Request> {
		let files = match &said.event {
			PostEvent::Posted(post) if !post.files.is_empty() => {
				let threads = VendorThreads::of(self.tag()).await?;
				said.read_files(&threads).await
			}
			_ => Vec::new(),
		};
		let mut request = match said.clone().into_request(files) {
			Some(request) => request,
			None => said
				.into_revision()
				.ok_or_else(|| bevyhow!("a post's event is no request"))?,
		};
		request.extensions.insert(arrival);
		request.xok()
	}

	/// Send back the text a route answered something said with, under the
	/// change's token, so a bot needs no model.
	async fn answer(
		&self,
		rows: &FeedRows,
		said: PostArrival,
		change: &Change,
		response: Response,
	) -> Result {
		// an edit is a note, which nobody answers
		if !matches!(said.event, PostEvent::Posted(_)) {
			return OK;
		}
		let text = response.text().await?;
		let answer = self
			.tag()
			.get_cloned::<PostArrivals>()
			.await
			.unwrap_or_default()
			.answer;
		if text.trim().is_empty() || !answer.sends(ThreadActorKind::Agent) {
			return OK;
		}
		let token = CallToken::new(format!("{}/{}", rows.key(), change.id));
		let sent = VendorThreads::of(self.tag())
			.await?
			.send_split(said.thread.id.clone(), vec![text.into()], None, token)
			.await;
		// the route has done its work, so it is not asked again for this
		if let Err(err) = sent {
			warn!(
				"an answer was not sent to `{}`, and is parked in \
				 `changes/failed`: {err}",
				said.address()
			);
			let failed = Change::named(
				change.resource.clone(),
				"unsent",
				said.thread.id,
				change.id.clone(),
			);
			rows.park(failed, err.to_string()).await?;
		}
		OK
	}
}

#[cfg(test)]
mod test {
	use super::super::feed::test::*;
	use super::*;
	use std::sync::Arc;
	use std::sync::Mutex;

	/// A router answering each item's status, and what it was sent.
	fn router(
		world: &mut World,
		answer: fn(&str) -> StatusCode,
	) -> (AsyncEntity, Arc<Mutex<Vec<String>>>) {
		let sent = Arc::new(Mutex::new(Vec::new()));
		let router = world
			.spawn(exchange_ext::handler({
				let sent = sent.clone();
				move |cx| {
					let arrival =
						ChangeArrival::expect(&cx.input, "changes/orders")
							.unwrap();
					let item = arrival.change.event.item().unwrap().clone();
					sent.lock().unwrap().push(arrival.change.id.to_string());
					Response::from_status(answer(&item))
				}
			}))
			.id();
		(world.resource::<AsyncWorld>().entity(router), sent)
	}

	/// One item's are sent in order, a `404` being an answer.
	#[beet::test]
	async fn sends_each_once() {
		let (mut world, tag) = tag();
		let (router, sent) = router(&mut world, |item| match item {
			"gone" => StatusCode::NOT_FOUND,
			_ => StatusCode::OK,
		});
		let script = ScriptedFeed::default();
		script.then(&[("a", 1), ("gone", 1), ("a", 2)], "1");
		let feed = feed(&tag, &script, &tables());
		let state = world
			.run_async_local_then(move |_| async move {
				feed.pass().await.unwrap();
				feed.dispatch(&router).await.unwrap();
				feed.dispatch(&router).await.unwrap();
				feed.state().await.unwrap()
			})
			.await;
		state.waiting.xpect_eq(0);
		state.parked.xpect_eq(0);
		sent.lock()
			.unwrap()
			.clone()
			.xpect_eq(vec!["a@1", "gone@1", "a@2"]);
	}

	/// One that fails waits for its next try, holding up its own item alone.
	#[beet::test]
	async fn a_failure_holds_up_its_item() {
		let (mut world, tag) = tag();
		let (router, sent) = router(&mut world, |item| match item {
			"bad" => StatusCode::INTERNAL_SERVER_ERROR,
			_ => StatusCode::OK,
		});
		let script = ScriptedFeed::default();
		script.then(&[("bad", 1), ("bad", 2), ("a", 1)], "1");
		let feed = feed(&tag, &script, &tables());
		let state = world
			.run_async_local_then(move |_| async move {
				feed.pass().await.unwrap();
				feed.dispatch(&router).await.unwrap();
				feed.state().await.unwrap()
			})
			.await;
		state.waiting.xpect_eq(2);
		sent.lock().unwrap().clone().xpect_eq(vec!["bad@1", "a@1"]);
	}

	#[beet::test]
	fn gives_up_in_hours() {
		ChangeFeed::retry_at(0).xpect_some();
		ChangeFeed::retry_at(6).xpect_some();
		ChangeFeed::retry_at(7).xpect_none();
		ChangeFeed::retry_at(100).xpect_none();
	}
}
