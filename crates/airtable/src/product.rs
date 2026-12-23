//! [`Airtable`], the tables of one base.
use crate::base::*;
use crate::feed::*;
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The tables of one base, ie
/// `<Airtable account=$entity:studio tenant="Orders" verbs=["table"]/>`.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Airtable>)]
pub struct Airtable {
	/// The [`AirtableAccount`] it signs in with.
	#[entities]
	pub account: Entity,
	/// The base by name or id, needed where the token reaches several.
	#[reflect(default)]
	pub tenant: Option<SmolStr>,
	/// The verbs to mount, see [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `table-rows`, of every table there is.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to poll, an hour by default: a workspace that pays nothing is
	/// allowed a thousand calls a month.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl Airtable {
	/// [Five requests a second](https://airtable.com/developers/web/api/rate-limits)
	/// of one base, and one more costs half a minute.
	const PACE: Pace = Pace {
		at_once: 2,
		per_minute: 240,
		..Pace::UNLIMITED
	};
}

impl ProductTag for Airtable {
	const ID: &'static str = "airtable";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }
	fn tenant(&self) -> Option<&str> { self.tenant.as_deref() }

	/// `schema.bases:read` tells which base is meant, and what its columns
	/// are. What is written is answered whole only to a token that reads.
	fn scopes() -> Vec<ScopeNeed> {
		const SCHEMA: &str = "schema.bases:read";
		const READ: &str = "schema.bases:read data.records:read";
		const WRITE: &str =
			"schema.bases:read data.records:read data.records:write";
		[
			("table/list", SCHEMA),
			("table/columns", SCHEMA),
			("table/rows", READ),
			("table/find", READ),
			("table/append", WRITE),
			("table/update", WRITE),
			("table/upsert", WRITE),
			("table/remove", WRITE),
			(
				"watch/table-rows",
				"schema.bases:read data.records:read webhook:manage",
			),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		let api = mount.api(
			Url::parse(AirtableAccount::BASE)?,
			Audience::Account,
			AirtableReader,
		)?;
		let base = AirtableBase {
			api: mount.paced(api, Self::PACE)?,
			tenant: mount.tenant()?,
		};
		mount.contract(SharedTables::new(base.clone()))?;
		mount.feed(AirtableChanges { base: base.clone() });
		mount.hook(AirtableHook { base });
		OK
	}
}
