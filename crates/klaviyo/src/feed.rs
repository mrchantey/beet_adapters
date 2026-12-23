//! What has changed in the lists and profiles of a [`KlaviyoClient`], asked for
//! by time.
use crate::client::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::VecDeque;
use std::sync::Arc;

/// Which of those a list knows are being read. Klaviyo has no one listing of
/// them: whoever leaves a list is no longer on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListStage {
	/// On the list, by when they joined.
	Joined,
	/// Unsubscribed or taken from it, by when they were.
	Left,
	/// On the list, and mailed nothing by the account since a time.
	Blocked,
}

impl ListStage {
	const ALL: [Self; 3] = [Self::Joined, Self::Left, Self::Blocked];

	fn word(self) -> &'static str {
		match self {
			Self::Joined => "joined",
			Self::Left => "left",
			Self::Blocked => "blocked",
		}
	}
}

/// Where a walk of several lists goes on: how far into which stage of the first
/// of those left, written `left:<id>,<id>:<cursor>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ListWalk {
	stage: ListStage,
	audiences: VecDeque<SmolStr>,
	cursor: Option<SmolStr>,
}

/// Somebody a list knows.
pub(crate) struct WalkedProfile {
	pub audience: SmolStr,
	pub profile: WireProfile,
	pub is_member: bool,
	/// When what the stage reads happened.
	pub changed: Option<Timestamp>,
}

impl ListWalk {
	pub fn new(audiences: impl IntoIterator<Item = SmolStr>) -> Self {
		Self {
			stage: ListStage::Joined,
			audiences: audiences.into_iter().collect(),
			cursor: None,
		}
	}

	pub fn read(page: &PageCursor) -> Result<Self> {
		let mut parts = page.as_str().splitn(3, ':');
		let mut read = || {
			let stage = parts.next()?;
			let stage = ListStage::ALL
				.into_iter()
				.find(|held| held.word() == stage)?;
			Self {
				stage,
				audiences: parts.next()?.split(',').map(SmolStr::new).collect(),
				cursor: parts
					.next()
					.filter(|cursor| !cursor.is_empty())
					.map(SmolStr::new),
			}
			.xsome()
		};
		read().ok_or_else(|| {
			bevyhow!("`{}` is no page of Klaviyo's", page.as_str())
		})
	}

	/// Where to go on, `next` being the stage's own next page. Everyone blocked
	/// is on the list still, so only what changed `since` a time needs them.
	fn onward(
		mut self,
		next: Option<SmolStr>,
		is_since: bool,
	) -> Option<PageCursor> {
		if next.is_none() {
			self.stage = match self.stage {
				ListStage::Joined => ListStage::Left,
				ListStage::Left if is_since => ListStage::Blocked,
				_ => {
					self.audiences.pop_front();
					ListStage::Joined
				}
			};
		}
		if self.audiences.is_empty() {
			return None;
		}
		PageCursor::new(format!(
			"{}:{}:{}",
			self.stage.word(),
			self.audiences.make_contiguous().join(","),
			next.unwrap_or_default()
		))
		.xsome()
	}
}

impl KlaviyoClient {
	pub(crate) const SUBSCRIPTIONS: &'static str = "subscriptions";
	pub(crate) const CONTACTS: &'static str = "contacts";

	/// A few calls for each list watched, of the many it allows.
	const INTERVAL: Duration = Duration::from_secs(5 * 60);

	/// Who joined and left every list watched, and whom the account stopped
	/// mailing.
	pub(crate) fn changed_subscriptions(
		&self,
	) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: Self::SUBSCRIPTIONS.into(),
			// what each cursor covers, so naming others begins again
			scope: match self.audiences.is_empty() {
				true => FeedScope::Account(self.account.clone()),
				false => FeedScope::Known(
					self.audiences
						.iter()
						.map(AudienceId::as_str)
						.collect::<Vec<_>>()
						.join(",")
						.into(),
				),
			},
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page: Option<PageCursor>| {
				let this = this.clone();
				Box::pin(async move {
					let walk = match page {
						Some(page) => ListWalk::read(&page)?,
						None => ListWalk::new(this.watched().await?),
					};
					let page = this
						.walk("list changed subscriptions", since, walk)
						.await?;
					Paged {
						next: page.next,
						items: page
							.items
							.into_iter()
							.filter_map(|held| {
								Some((
									held.audience,
									held.profile.attributes.email?,
									held.changed?,
								))
							})
							.map(|(audience, email, changed)| {
								ChangedSubscription {
									audience: AudienceId::parse(&audience)?,
									email,
									changed,
								}
								.xok()
							})
							.collect::<Result<Vec<_>>>()?,
					}
					.xok()
				}) as Reply<_>
			},
			lists_all: true,
		}
	}

	/// The profiles of the account, each item a [`ContactId`].
	pub(crate) fn changed_contacts(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: Arc::new(self.clone()),
			resource: Self::CONTACTS.into(),
			scope: FeedScope::Account(self.account.clone()),
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page: Option<PageCursor>| {
				let this = this.clone();
				Box::pin(async move {
					let (profiles, next) = this
						.updated_profiles(
							"list changed contacts",
							since,
							page.as_ref(),
						)
						.await?;
					Paged {
						items: profiles
							.into_iter()
							.filter_map(|profile| {
								ModifiedItem {
									modified: profile.attributes.updated?,
									id: profile.id,
								}
								.xsome()
							})
							.collect(),
						next,
					}
					.xok()
				}) as Reply<_>
			},
			lists_all: true,
		}
	}

	/// A page of those each list of `walk` knows in turn, or of those among
	/// them something happened to at or after `since`.
	pub(crate) async fn walk(
		&self,
		action: &'static str,
		since: Option<Timestamp>,
		walk: ListWalk,
	) -> Result<Paged<WalkedProfile>> {
		let Some(audience) = walk.audiences.front().cloned() else {
			return Paged::whole(Vec::new()).xok();
		};
		let from = |field: &str| {
			since.map(|since| {
				format!("greater-or-equal({field},{})", since.format_iso8601())
			})
		};
		// 1. the oldest first, so one that changes as they are read comes again
		let (list, filter, sort) = match walk.stage {
			ListStage::Joined => (
				Some(audience.as_str()),
				from("joined_group_at"),
				"joined_group_at",
			),
			ListStage::Left => {
				const FIELD: &str =
					"subscriptions.email.marketing.list_suppressions.timestamp";
				let whose = format!(
					"equals(subscriptions.email.marketing.list_suppressions.list_id,{})",
					Self::quoted(&audience)
				);
				let filter = match from(FIELD) {
					Some(from) => format!("{whose},{from}"),
					None => whose,
				};
				(None, Some(filter), FIELD)
			}
			ListStage::Blocked => {
				const FIELD: &str =
					"subscriptions.email.marketing.suppression.timestamp";
				(None, from(FIELD), FIELD)
			}
		};
		let query = ProfileQuery {
			filter,
			sort: Some(sort),
			cursor: walk.cursor.as_deref(),
			is_consent: true,
		};
		let page = self.profiles(action, list, query).await?;
		let next = page.next()?;
		// 2. only those of this list
		let stage = walk.stage;
		let members = match stage {
			ListStage::Blocked => {
				self.members_among(action, &audience, &page.data).await?
			}
			_ => Vec::new(),
		};
		let items = page
			.data
			.into_iter()
			.filter(|profile| {
				stage != ListStage::Blocked || members.contains(&profile.id)
			})
			.map(|profile| WalkedProfile {
				audience: audience.clone(),
				is_member: stage != ListStage::Left,
				changed: match stage {
					ListStage::Joined => profile.attributes.joined_group_at,
					ListStage::Left => profile
						.suppressed_from(&audience)
						.map(|held| held.timestamp),
					ListStage::Blocked => {
						profile.suppressed().map(|held| held.timestamp)
					}
				},
				profile,
			})
			// a filter may match by one suppression and the time of another
			.filter(|held| {
				since.is_none_or(|since| {
					held.changed.is_none_or(|changed| changed >= since)
				})
			})
			.collect();
		Paged {
			items,
			next: walk.onward(next, since.is_some()),
		}
		.xok()
	}

	/// The ids of those of `profiles` on a list.
	async fn members_among(
		&self,
		action: &'static str,
		list: &str,
		profiles: &[WireProfile],
	) -> Result<Vec<SmolStr>> {
		/// So the address of the request stays short.
		const ASKED: usize = 25;
		let emails = profiles
			.iter()
			.filter_map(|profile| profile.attributes.email.as_deref())
			.collect::<Vec<_>>();
		let mut members = Vec::new();
		for emails in emails.chunks(ASKED) {
			let query = ProfileQuery {
				filter: Self::by_email(emails.iter().copied()).xsome(),
				..default()
			};
			let page = self.profiles(action, Some(list), query).await?;
			members.extend(page.data.into_iter().map(|profile| profile.id));
		}
		members.xok()
	}

	/// A page of the profiles, or of those changed at or after `since`, the
	/// oldest change first, so one that changes as they are read comes again.
	pub(crate) async fn updated_profiles(
		&self,
		action: &'static str,
		since: Option<Timestamp>,
		page: Option<&PageCursor>,
	) -> Result<(Vec<WireProfile>, Option<PageCursor>)> {
		let query = ProfileQuery {
			// it answers those changed after a time, and not those at it
			filter: since.map(|since| {
				let before = since - Duration::from_millis(1);
				format!("greater-than(updated,{})", before.format_iso8601())
			}),
			sort: Some("updated"),
			cursor: page.map(PageCursor::as_str),
			is_consent: false,
		};
		let page = self.profiles(action, None, query).await?;
		let next = page.next()?.map(PageCursor::new);
		let profiles = page
			.data
			.into_iter()
			.filter(|profile| {
				since.is_none_or(|since| {
					profile
						.attributes
						.updated
						.is_none_or(|updated| updated >= since)
				})
			})
			.collect();
		(profiles, next).xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each stage of a list is read to its end, then the list after.
	#[beet::test]
	fn walks_each_list() {
		let onward = |page: PageCursor, next: Option<&str>, is_since: bool| {
			ListWalk::read(&page)
				.unwrap()
				.onward(next.map(SmolStr::new), is_since)
		};
		let next = ListWalk::new(["L1", "L2"].map(SmolStr::new))
			.onward(Some("a:b=".into()), true)
			.unwrap();
		next.as_str().xpect_eq("joined:L1,L2:a:b=");
		let next = onward(next, None, true).unwrap();
		next.as_str().xpect_eq("left:L1,L2:");
		let next = onward(next, None, true).unwrap();
		next.as_str().xpect_eq("blocked:L1,L2:");
		let next = onward(next, None, true).unwrap();
		next.as_str().xpect_eq("joined:L2:");
		// nobody is blocked twice where everyone is listed
		let next = onward(next, None, false).unwrap();
		next.as_str().xpect_eq("left:L2:");
		onward(next, None, false).xpect_none();
		ListWalk::read(&PageCursor::new("100")).xpect_err();
	}
}
