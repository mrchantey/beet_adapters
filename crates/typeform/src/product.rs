//! [`Typeform`], the tag.
use crate::client::*;
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The forms of a [`TypeformAccount`] and what was answered, on [`Forms`].
///
/// ```bsx
/// <Typeform account=$entity:studio verbs=["forms"]
/// 	watch=["form-responses"] forms=["u6nXL7"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Typeform>)]
pub struct Typeform {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `form-responses` for what is submitted to each of
	/// [`forms`](Self::forms).
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The ids of the forms to watch, the part of an address after `/to/`.
	#[reflect(default)]
	pub forms: Vec<SmolStr>,
	/// How often to ask what was submitted, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for Typeform {
	const ID: &'static str = "typeform";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// By [its scopes](https://www.typeform.com/developers/get-started/scopes/).
	/// Responses are read beside the form they are of.
	fn scopes() -> Vec<ScopeNeed> {
		const RESPONSES: &str = "forms:read responses:read";
		[
			("forms/list", "forms:read"),
			("forms/get", "forms:read"),
			("forms/responses", RESPONSES),
			("forms/response", RESPONSES),
			("watch/form-responses", RESPONSES),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. "two requests per second, per Typeform account"
		// (<https://www.typeform.com/developers/get-started/>)
		let base = mount.vendor::<TypeformAccount>()?.base()?;
		let api = mount.api(base.clone(), Audience::Account, TypeformReader)?;
		let client = TypeformClient {
			api: mount.paced(api, Pace {
				at_once: 2,
				per_minute: 120,
				..Pace::UNLIMITED
			})?,
			account: mount.account()?.clone(),
			host: base.host().unwrap_or_default().into(),
			forms: self
				.forms
				.iter()
				.map(|form| FormId::parse(form))
				.collect::<Result<Vec<_>, _>>()?,
		};
		// 2. its verbs, its feed and its hook
		if self.forms.is_empty()
			&& self
				.watch
				.iter()
				.any(|watch| watch == TypeformClient::RESOURCE)
		{
			bevybail!(
				"name the forms to watch, ie `forms=[\"u6nXL7\"]`, each by the \
				 part of its address after `/to/`"
			);
		}
		mount.contract(Forms::new(client.clone()))?;
		mount.feed(client.feed());
		mount.hook(TypeformHook(client));
		OK
	}
}
