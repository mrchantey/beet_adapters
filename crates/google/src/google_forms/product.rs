//! [`GoogleForms`], the tag.
use super::api::*;
use super::feed::*;
use super::forms::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The forms of a [`GoogleAccount`] and what was answered, on [`Forms`].
///
/// ```bsx
/// <GoogleForms account=$entity:office verbs=["forms"]
/// 	watch=["form-responses"] forms=["1IntakeOfThePottery"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleForms>)]
pub struct GoogleForms {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `form-responses` for what is submitted to each of
	/// [`forms`](Self::forms).
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// The ids of the forms to watch, the part of an address between `/d/` and
	/// `/edit`.
	#[reflect(default)]
	pub forms: Vec<SmolStr>,
	/// How often to ask what was submitted, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl GoogleForms {
	const BODY: &'static str = "https://www.googleapis.com/auth/forms.body";
	const BODY_READONLY: &'static str =
		"https://www.googleapis.com/auth/forms.body.readonly";
	const RESPONSES: &'static str =
		"https://www.googleapis.com/auth/forms.responses.readonly";
	const DRIVE: &'static str = "https://www.googleapis.com/auth/drive";
	const DRIVE_READONLY: &'static str =
		"https://www.googleapis.com/auth/drive.readonly";
	const DRIVE_METADATA: &'static str =
		"https://www.googleapis.com/auth/drive.metadata";
	const DRIVE_METADATA_READONLY: &'static str =
		"https://www.googleapis.com/auth/drive.metadata.readonly";
	/// Only what this app made, or a person opened with it.
	const DRIVE_FILE: &'static str =
		"https://www.googleapis.com/auth/drive.file";
}

impl ProductTag for GoogleForms {
	const ID: &'static str = "google_forms";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the discovery document lists them for each method.
	fn scopes() -> Vec<ScopeNeed> {
		let form: &[&[&str]] = &[
			&[Self::BODY_READONLY],
			&[Self::BODY],
			&[Self::DRIVE_READONLY],
			&[Self::DRIVE],
			&[Self::DRIVE_FILE],
		];
		// what was asked says how an answer reads
		let responses: &[&[&str]] = &[
			&[Self::RESPONSES, Self::BODY_READONLY],
			&[Self::RESPONSES, Self::BODY],
			&[Self::RESPONSES, Self::DRIVE_READONLY],
			&[Self::DRIVE],
			&[Self::DRIVE_FILE],
		];
		[
			("forms/list", &[
				&[Self::DRIVE_METADATA_READONLY] as &[&str],
				&[Self::DRIVE_METADATA],
				&[Self::DRIVE_READONLY],
				&[Self::DRIVE],
				&[Self::DRIVE_FILE],
			] as &[&[&str]]),
			("forms/get", form),
			("forms/responses", responses),
			("forms/response", responses),
			("watch/form-responses", &[
				&[Self::RESPONSES],
				&[Self::DRIVE],
				&[Self::DRIVE_FILE],
			]),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|set| set.iter().copied().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. half of what one person has a minute for listing responses, the
		// dearest there is
		// (<https://developers.google.com/workspace/forms/api/limits>)
		mount.vendor::<GoogleAccount>()?;
		let api = mount.api(
			Url::parse("https://forms.googleapis.com/")?,
			Audience::Account,
			GoogleReader,
		)?;
		let drive = mount.api(
			Url::parse("https://www.googleapis.com/")?,
			Audience::Account,
			GoogleReader,
		)?;
		let api = GoogleFormsApi {
			api: mount.paced(api, Pace {
				at_once: 4,
				per_minute: 90,
				..Pace::UNLIMITED
			})?,
			drive,
		};
		// 2. a feed for each form named
		mount.contract(Forms::new(GoogleFormsProvider { api: api.clone() }))?;
		if self.forms.is_empty()
			&& self
				.watch
				.iter()
				.any(|watch| watch == GoogleFormsFeed::RESOURCE)
		{
			bevybail!(
				"name the forms to watch, ie `forms=[\"1Intake\"]`, each by the \
				 part of its address between `/d/` and `/edit`"
			);
		}
		for form in &self.forms {
			mount.feed(GoogleFormsFeed::new(
				api.clone(),
				FormId::parse(form)?,
				Duration::from_secs(5 * 60),
			));
		}
		OK
	}
}
