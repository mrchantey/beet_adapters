//! [`GoogleContacts`], the tag.
use super::api::*;
use super::contacts::*;
use super::feed::*;
use super::reader::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The contacts a [`GoogleAccount`]'s person keeps, on the `contacts` contract.
///
/// ```bsx
/// <GoogleContacts account=$entity:office
/// 	verbs=["contacts", "contacts/create"] watch=["contacts"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleContacts>)]
pub struct GoogleContacts {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `contacts` for each one added, changed or deleted.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask what changed, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl GoogleContacts {
	const ALL: &'static str = "https://www.googleapis.com/auth/contacts";
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/contacts.readonly";
	/// The reference gives no figure for a minute, the user's console does.
	const PACE: Pace = Pace {
		at_once: 4,
		..Pace::UNLIMITED
	};
	/// "Mutate requests for the same user should be sent sequentially"
	/// (<https://developers.google.com/people/api/rest/v1/people/updateContact>).
	const WRITE_PACE: Pace = Pace {
		at_once: 1,
		..Pace::UNLIMITED
	};
}

impl ProductTag for GoogleContacts {
	const ID: &'static str = "google_contacts";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// By each method's page.
	fn scopes() -> Vec<ScopeNeed> {
		let read: &[&str] = &[Self::READONLY, Self::ALL];
		let write: &[&str] = &[Self::ALL];
		[
			("contacts/list", read),
			("contacts/updated", read),
			("contacts/get", read),
			("contacts/find", read),
			("watch/contacts", read),
			("contacts/create", write),
			("contacts/update", write),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|scope| [*scope].into_iter().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<GoogleAccount>()?;
		let api = GoogleAccount::client_read_by(
			mount,
			GoogleContactsApi::BASE,
			GoogleContactsReader,
		)?;
		let api = GoogleContactsApi {
			reads: mount.paced(api.clone(), Self::PACE)?,
			writes: mount.paced(api, Self::WRITE_PACE)?,
		};
		mount.contract(ContactBook::new(GooglePeople { api: api.clone() }))?;
		let scope = FeedScope::Account(mount.account()?.clone());
		mount.feed(GoogleContactsFeed { api, scope });
		OK
	}
}
