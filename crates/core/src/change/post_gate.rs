//! Which posts a feed takes, asked before any is stored.
use super::feed_rows::*;
use crate::prelude::*;
use beet::prelude::*;

/// What a product's [`PostArrivals`] says of who may write to it, asked of
/// each post as it lands, so one dropped is never stored.
pub(super) struct PostGate<'a> {
	tag: &'a AsyncEntity,
	rows: &'a FeedRows,
	arrivals: PostArrivals,
}

impl<'a> PostGate<'a> {
	/// The resource it stands before.
	pub const RESOURCE: &'static str = "posts";

	pub async fn new(tag: &'a AsyncEntity, rows: &'a FeedRows) -> Self {
		Self {
			arrivals: tag
				.get_cloned::<PostArrivals>()
				.await
				.unwrap_or_default(),
			tag,
			rows,
		}
	}

	/// Those of `changes` to be stored, in their order: of what was said, only
	/// what concerns the account, is by somebody it allows and is within
	/// their hour.
	pub async fn admit(&self, changes: Vec<Change>) -> Result<Vec<Change>> {
		let mut admitted = Vec::<Change>::with_capacity(changes.len());
		for change in changes {
			// a `Lost`, or anything else about the feed, says nothing
			if change.body.is_none() {
				admitted.push(change);
				continue;
			}
			match PostArrival::from_change(&change) {
				Ok(arrival) => {
					if self.admits(&change, &arrival, &admitted).await? {
						admitted.push(change);
					}
				}
				// one that will not read stops no other
				Err(err) => admitted.push(Change::unread(
					change.resource,
					change.id,
					err.to_string(),
				)),
			}
		}
		admitted.xok()
	}

	async fn admits(
		&self,
		change: &Change,
		arrival: &PostArrival,
		admitted: &[Change],
	) -> Result<bool> {
		// 1. one told again neither lands nor counts
		if admitted.iter().any(|other| other.id == change.id)
			|| self.rows.has_seen(change).await?
		{
			return Ok(false);
		}
		// 2. somebody who may write
		let author = match &arrival.event {
			PostEvent::Posted(post) | PostEvent::Edited(post) => {
				Some(post.author.id())
			}
			PostEvent::Deleted { author, .. } => author.as_ref(),
		};
		if author.is_some_and(|author| !self.arrivals.allows(author)) {
			return Ok(false);
		}
		// 3. of the account, or in a thread it is already in or about to be
		let concerns = arrival.concerns_account(self.tag).await?
			|| self.is_expected(change, arrival, admitted).await?;
		if !concerns {
			return Ok(false);
		}
		// 4. within their hour, an edit costing no answer
		let (Some(author), PostEvent::Posted(_)) = (author, &arrival.event)
		else {
			return Ok(true);
		};
		let hourly = self.arrivals.hourly;
		let is_taken = self.rows.take_post(author.as_str(), hourly).await?;
		if !is_taken {
			warn!(
				"a post to `{}` was dropped: its author wrote {hourly} in an \
				 hour, all `PostArrivals` takes",
				arrival.address()
			);
		}
		is_taken.xok()
	}

	/// Whether the thread is only waiting to be opened, by a post that landed
	/// before this one and has not been sent.
	async fn is_expected(
		&self,
		change: &Change,
		arrival: &PostArrival,
		admitted: &[Change],
	) -> Result<bool> {
		let is_told = match &arrival.event {
			PostEvent::Posted(_) => matches!(
				arrival.thread.kind,
				VendorThreadKind::Subthread { .. }
			),
			PostEvent::Edited(_) | PostEvent::Deleted { .. } => true,
		};
		if !is_told {
			return Ok(false);
		}
		let is_same = |other: &Change| {
			other.body.is_some() && other.event.item() == change.event.item()
		};
		if admitted.iter().any(is_same) {
			return Ok(true);
		}
		self.rows
			.waiting()
			.await?
			.iter()
			.any(|row| is_same(&row.change))
			.xok()
	}
}

#[cfg(test)]
mod test {
	use super::super::feed::test::*;
	use super::*;

	/// Something `author` said in a channel, or in a subthread of it.
	fn said(
		post: &str,
		author: &str,
		subthread: Option<&str>,
		addressed: bool,
	) -> Change {
		let channel = VendorThreadId::parse("C1").unwrap();
		let id = subthread.map(|id| VendorThreadId::parse(id).unwrap());
		PostArrival {
			product: "shop".into(),
			account: "main".into(),
			thread: VendorThread {
				id: id.clone().unwrap_or_else(|| channel.clone()),
				name: None,
				kind: match id {
					Some(_) => VendorThreadKind::Subthread {
						parent: channel,
						beneath: None,
					},
					None => VendorThreadKind::Channel,
				},
			},
			event: PostEvent::Posted(VendorPost {
				id: VendorPostId::parse(post).unwrap(),
				author: ThreadActor::new_with_id(
					VendorActor::id("shop", author).unwrap(),
					author,
					ThreadActorKind::User,
				),
				text: "hello".into(),
				files: Vec::new(),
				sent: Timestamp::from_secs(1),
				reply_to: None,
				thread: None,
			}),
			addressed,
		}
		.into_change(post.into())
	}

	/// The ids of what lands of `changes`, landed in turn under `arrivals`.
	async fn landed(
		arrivals: PostArrivals,
		changes: Vec<Vec<Change>>,
	) -> Vec<String> {
		let mut world = (AsyncPlugin, StorePlugin).into_world();
		let store = tables();
		let root = world
			.spawn((
				PackageStore::root(BlobStore::temp()),
				store.clone(),
				PackageTableStore,
			))
			.id();
		let tag = world.spawn((ChildOf(root), arrivals)).id();
		world
			.run_async_local_then(move |world| async move {
				let feed = ChangeFeed::rows_alone(
					world.entity(tag),
					"main",
					"shop",
					"posts",
				)
				.with_tables(store);
				for changes in changes {
					feed.land(changes).await.unwrap();
				}
				feed.rows()
					.await
					.unwrap()
					.waiting()
					.await
					.unwrap()
					.into_iter()
					.map(|row| row.change.id.to_string())
					.collect()
			})
			.await
	}

	#[beet::test]
	async fn takes_what_concerns_the_account() {
		landed(default(), vec![
			// chatter, and a subthread it is not in
			vec![
				said("p1", "U1", None, false),
				said("p2", "U1", Some("T1"), false),
			],
			// addressed in a subthread, whose next post need not be
			vec![said("p3", "U1", Some("T1"), true)],
			vec![said("p4", "U2", Some("T1"), false)],
		])
		.await
		.xpect_eq(vec!["p3".to_string(), "p4".into()]);
	}

	#[beet::test]
	async fn takes_only_who_is_allowed() {
		let arrivals = PostArrivals {
			allow: vec![VendorActor::id("shop", "U1").unwrap()],
			..default()
		};
		landed(arrivals, vec![vec![
			said("p1", "U1", None, true),
			said("p2", "U2", None, true),
		]])
		.await
		.xpect_eq(vec!["p1".to_string()]);
	}

	/// One told twice counts once, and one person's hour is not another's.
	#[beet::test]
	async fn takes_so_many_an_hour() {
		let arrivals = PostArrivals {
			hourly: 2,
			..default()
		};
		landed(arrivals, vec![vec![said("p1", "U1", None, true)], vec![
			said("p1", "U1", None, true),
			said("p2", "U1", None, true),
			said("p3", "U1", None, true),
			said("p4", "U2", None, true),
		]])
		.await
		.xpect_eq(vec!["p1".to_string(), "p2".into(), "p4".into()]);
	}
}
