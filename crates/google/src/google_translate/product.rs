//! [`GoogleTranslate`], the tag.
use super::client::*;
use super::reader::*;
use super::verbs::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Texts and documents in another language, by Google Translate, charged to a
/// Google Cloud project of the [`GoogleAccount`]'s.
///
/// ```bsx
/// <GoogleTranslate account=$entity:office project="pottery-1234"
/// 	verbs=["google_translate/translate", "google_translate/languages"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleTranslate>)]
pub struct GoogleTranslate {
	#[entities]
	pub account: Entity,
	/// The id or number of the Google Cloud project to ask in and to charge.
	pub project: SmolStr,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl GoogleTranslate {
	const TRANSLATION: &'static str =
		"https://www.googleapis.com/auth/cloud-translation";
	const PLATFORM: &'static str =
		"https://www.googleapis.com/auth/cloud-platform";
	/// Half of what a project has a minute for listing languages, the least
	/// there is (<https://docs.cloud.google.com/translate/quotas>).
	const PACE: Pace = Pace {
		at_once: 8,
		per_minute: 300,
		..Pace::UNLIMITED
	};
}

impl ProductTag for GoogleTranslate {
	const ID: &'static str = "google_translate";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// By each method's page, the narrower first.
	fn scopes() -> Vec<ScopeNeed> {
		[
			"google_translate/translate",
			"google_translate/detect",
			"google_translate/languages",
			"google_translate/translate-document",
		]
		.map(|used_by| ScopeNeed {
			used_by,
			any_of: [Self::TRANSLATION, Self::PLATFORM]
				.map(|scope| [scope].into_iter().collect())
				.to_vec(),
		})
		.to_vec()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<GoogleAccount>()?;
		// a person's token names no project to charge
		// (<https://docs.cloud.google.com/docs/authentication/rest>)
		let api = GoogleAccount::client_read_by(
			mount,
			&GoogleTranslateClient::base(&self.project)?,
			GoogleTranslateReader,
		)?
		.with_header("x-goog-user-project", &self.project);
		mount.own(GoogleTranslateClient {
			api: mount.paced(api, Self::PACE)?,
			project: self.project.clone(),
		});
		mount.verb(
			Verb::money::<GoogleTranslateText>("google_translate/translate")
				.shows(GoogleTranslateText::describe),
		);
		mount.verb(
			Verb::money::<GoogleTranslateDetect>("google_translate/detect")
				.shows(GoogleTranslateDetect::describe),
		);
		mount.verb(Verb::read::<GoogleTranslateLanguages>(
			"google_translate/languages",
		));
		mount.verb(
			Verb::money::<GoogleTranslateDocument>(
				"google_translate/translate-document",
			)
			.shows(GoogleTranslateDocument::describe),
		);
		OK
	}
}
