//! [`Jotform`], the tag.
use crate::client::*;
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The forms of a [`JotformAccount`] and what was answered, on [`Forms`].
///
/// ```bsx
/// <Jotform account=$entity:studio zone="America/New_York" verbs=["forms"]
/// 	watch=["form-responses"] forms=["251234567890123"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Jotform>)]
pub struct Jotform {
	#[entities]
	pub account: Entity,
	/// The zone Jotform writes its times in, which none of them says, ie
	/// `America/New_York`.
	pub zone: SmolStr,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `form-responses` for what is submitted and edited.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The ids of the forms to watch, the number each address ends in, every
	/// form of the account where there are none.
	#[reflect(default)]
	pub forms: Vec<SmolStr>,
	/// How often to ask what was submitted, a quarter of an hour by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for Jotform {
	const ID: &'static str = "jotform";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// A key reads or does everything, which Jotform does not tell.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		let base = mount.vendor::<JotformAccount>()?.base()?;
		let api = mount.api(base, Audience::Account, JotformReader)?;
		let client = JotformClient {
			// it tells what a day may hold and nothing of a minute
			api: mount.paced(api, Pace {
				at_once: 2,
				per_minute: 60,
				..Pace::UNLIMITED
			})?,
			account: mount.account()?.clone(),
			zone: TimeZoneId::parse(&self.zone)?,
			forms: self
				.forms
				.iter()
				.map(|form| FormId::parse(form))
				.collect::<Result<Vec<_>, _>>()?,
		};
		mount.contract(Forms::new(client.clone()))?;
		mount.feed(client.feed());
		mount.hook(JotformHook(client));
		OK
	}
}
