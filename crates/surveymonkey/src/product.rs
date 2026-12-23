//! [`SurveyMonkey`], the tag.
use crate::client::*;
use crate::hook::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The surveys of a [`SurveyMonkeyAccount`] and what was answered, on
/// [`Forms`].
///
/// ```bsx
/// <SurveyMonkey account=$entity:studio verbs=["forms"]
/// 	watch=["form-responses"] forms=["105724755"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<SurveyMonkey>)]
pub struct SurveyMonkey {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `form-responses` for what is answered to each of
	/// [`forms`](Self::forms).
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The ids of the surveys to watch, as `forms/list` gives them.
	#[reflect(default)]
	pub forms: Vec<SmolStr>,
	/// How often to ask what was answered, a quarter of an hour by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl ProductTag for SurveyMonkey {
	const ID: &'static str = "surveymonkey";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// By [its scopes](https://api.surveymonkey.com/v3/docs#scopes). Answers
	/// are read beside the survey they are of, and by an account that pays.
	fn scopes() -> Vec<ScopeNeed> {
		const ANSWERS: &str = "surveys_read responses_read_detail";
		[
			("forms/list", "surveys_read"),
			("forms/get", "surveys_read"),
			("forms/responses", ANSWERS),
			("forms/response", ANSWERS),
			("watch/form-responses", "responses_read_detail"),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse(scopes)],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. "120 requests per minute"
		let account = mount.vendor::<SurveyMonkeyAccount>()?;
		let api = mount.api(
			account.base()?,
			Audience::Account,
			SurveyMonkeyReader,
		)?;
		let client = SurveyMonkeyClient {
			api: mount.paced(api, Pace {
				at_once: 4,
				per_minute: 120,
				..Pace::UNLIMITED
			})?,
			account: mount.account()?.clone(),
			surveys: self
				.forms
				.iter()
				.map(|survey| FormId::parse(survey))
				.collect::<Result<Vec<_>, _>>()?,
			held: default(),
		};
		// 2. its verbs, its feed and its hook
		if self.forms.is_empty()
			&& self
				.watch
				.iter()
				.any(|watch| watch == SurveyMonkeyClient::RESOURCE)
		{
			bevybail!(
				"name the surveys to watch, ie `forms=[\"105724755\"]`, each by \
				 its id in `forms/list`"
			);
		}
		mount.contract(Forms::new(client.clone()))?;
		mount.feed(client.feed());
		if let Some(name) = &account.hook_secret {
			mount.hook(SurveyMonkeyHook {
				client,
				key: mount.secret(name),
			});
		}
		OK
	}
}
