//! What has changed in the audiences of a [`MailchimpClient`], asked for by
//! modified time.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::VecDeque;

/// Where a walk of several audiences goes on: how far into the first of those
/// left, written `100:<id>,<id>`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AudienceWalk {
	offset: Offset,
	audiences: VecDeque<SmolStr>,
}

impl AudienceWalk {
	fn read(page: &PageCursor) -> Result<Self> {
		page.as_str()
			.split_once(':')
			.and_then(|(offset, audiences)| {
				Self {
					offset: Offset(offset.parse().ok()?),
					audiences: audiences.split(',').map(SmolStr::new).collect(),
				}
				.xsome()
			})
			.ok_or_else(|| {
				bevyhow!("`{}` is no page of Mailchimp's", page.as_str())
			})
	}

	/// Where to go on, `next` being the audience's own next page.
	fn onward(mut self, next: Option<Offset>) -> Option<PageCursor> {
		if next.is_none() {
			self.audiences.pop_front();
		}
		if self.audiences.is_empty() {
			return None;
		}
		let audiences = self.audiences.make_contiguous().join(",");
		let offset = next.unwrap_or_default().0;
		PageCursor::new(format!("{offset}:{audiences}")).xsome()
	}
}

impl MailchimpClient {
	pub(crate) const SUBSCRIPTIONS: &'static str = "subscriptions";
	pub(crate) const CONTACTS: &'static str = "contacts";

	/// A call for each audience watched, of the many it allows.
	const INTERVAL: Duration = Duration::from_secs(5 * 60);

	/// The subscriptions of every audience watched. One archived is a change
	/// like any other, and one deleted for good is told of by nothing.
	pub(crate) fn changed_subscriptions(
		&self,
	) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: Self::SUBSCRIPTIONS.into(),
			scope: match self.is_declared {
				true => FeedScope::Tenant(self.audience.clone()),
				false => FeedScope::Account(self.account.clone()),
			},
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page| {
				let this = this.clone();
				Box::pin(async move { this.walk(since, page).await })
					as Reply<_>
			},
			lists_all: true,
		}
	}

	/// The contacts of the one audience, each item a [`ContactId`].
	pub(crate) fn changed_contacts(&self) -> impl ChangeFeedProvider + use<> {
		let this = self.clone();
		ModifiedFeed {
			product: self.shared(),
			resource: Self::CONTACTS.into(),
			scope: FeedScope::Tenant(self.audience.clone()),
			interval: Self::INTERVAL,
			overlap: ModifiedFeed::<()>::OVERLAP,
			ask: move |since, page: Option<PageCursor>| {
				let this = this.clone();
				Box::pin(async move {
					let offset = Offset::read(page.as_ref())?;
					let audience = this.audience.get().await?.id;
					let (members, next) = this
						.members(
							"list changed contacts",
							&audience,
							since,
							offset,
						)
						.await?;
					Paged {
						items: members
							.into_iter()
							.map(|member| ModifiedItem {
								id: member.contact_id,
								modified: member.last_changed,
							})
							.collect(),
						next: next.map(Offset::cursor),
					}
					.xok()
				}) as Reply<_>
			},
			lists_all: true,
		}
	}

	/// A page of the changes of each audience in turn.
	async fn walk(
		&self,
		since: Option<Timestamp>,
		page: Option<PageCursor>,
	) -> Result<Paged<ChangedSubscription>> {
		let walk = match page {
			Some(page) => AudienceWalk::read(&page)?,
			None => AudienceWalk {
				offset: default(),
				audiences: self.watched().await?.into(),
			},
		};
		let Some(audience) = walk.audiences.front().cloned() else {
			return Paged::whole(Vec::new()).xok();
		};
		let (members, next) = self
			.members(
				"list changed subscriptions",
				&audience,
				since,
				walk.offset,
			)
			.await?;
		let audience = AudienceId::parse(&audience)?;
		Paged {
			items: members
				.into_iter()
				.filter_map(|member| {
					ChangedSubscription {
						audience: audience.clone(),
						email: member.email_address?,
						changed: member.last_changed,
					}
					.xsome()
				})
				.collect(),
			next: walk.onward(next),
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Each audience is read to its end, then the one after.
	#[beet::test]
	fn walks_each_audience() {
		let walk = AudienceWalk {
			offset: Offset(0),
			audiences: ["a1", "b2"].map(SmolStr::new).into(),
		};
		let next = walk.onward(Some(Offset(100))).unwrap();
		next.as_str().xpect_eq("100:a1,b2");
		let next = AudienceWalk::read(&next).unwrap().onward(None).unwrap();
		next.as_str().xpect_eq("0:b2");
		AudienceWalk::read(&next).unwrap().onward(None).xpect_none();
		AudienceWalk::read(&PageCursor::new("100")).xpect_err();
	}
}
