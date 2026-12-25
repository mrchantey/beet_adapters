//! [`GoogleSlides`], the tag.
use super::api::*;
use super::verbs::*;
use crate::editor::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The presentations of a [`GoogleAccount`], what is on their slides read and
/// written as Markdown.
///
/// ```bsx
/// <GoogleSlides account=$entity:office
/// 	verbs=["google_slides/list", "google_slides/read", "google_slides/create"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleSlides>)]
pub struct GoogleSlides {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl GoogleSlides {
	const ALL: &'static str = "https://www.googleapis.com/auth/presentations";
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/presentations.readonly";
	const DRIVE: &'static str = "https://www.googleapis.com/auth/drive";
	const DRIVE_READONLY: &'static str =
		"https://www.googleapis.com/auth/drive.readonly";
	const DRIVE_METADATA: &'static str =
		"https://www.googleapis.com/auth/drive.metadata";
	const DRIVE_METADATA_READONLY: &'static str =
		"https://www.googleapis.com/auth/drive.metadata.readonly";
	/// Reaches no presentation but those an app made or was handed.
	const DRIVE_FILE: &'static str =
		"https://www.googleapis.com/auth/drive.file";
}

impl ProductTag for GoogleSlides {
	const ID: &'static str = "google_slides";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// Of those the reference lists for each method, the ones that let it do
	/// what is asked here.
	fn scopes() -> Vec<ScopeNeed> {
		let read: &[&str] = &[
			Self::READONLY,
			Self::ALL,
			Self::DRIVE_FILE,
			Self::DRIVE_READONLY,
			Self::DRIVE,
		];
		let write: &[&str] = &[Self::ALL, Self::DRIVE_FILE, Self::DRIVE];
		[
			("google_slides/list", &[
				Self::DRIVE_METADATA_READONLY,
				Self::DRIVE_METADATA,
				Self::DRIVE_FILE,
				Self::DRIVE_READONLY,
				Self::DRIVE,
			] as &[&str]),
			("google_slides/read", read),
			("google_slides/picture", read),
			("google_slides/create", write),
			("google_slides/add", write),
			("google_slides/replace", write),
			("google_slides/notes", write),
			// Drive's to do, which takes no scope of the Slides api
			("google_slides/copy", &[Self::DRIVE_FILE, Self::DRIVE]),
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
		// 1. what one person has a minute
		// (<https://developers.google.com/workspace/slides/api/limits>)
		mount.vendor::<GoogleAccount>()?;
		let slides = |per_minute| -> Result<ApiClient> {
			let api =
				GoogleAccount::client(mount, "https://slides.googleapis.com/")?;
			mount.paced(api, Pace {
				at_once: 4,
				per_minute,
				..Pace::UNLIMITED
			})
		};
		let (read, write, picture) = (slides(600)?, slides(60)?, slides(60)?);
		let drive =
			GoogleAccount::client(mount, "https://www.googleapis.com/")?;
		mount.own(GoogleSlidesApi {
			read,
			write,
			picture,
			files: LinkedFiles::signed(mount)?,
			drive: DriveEditor {
				api: drive,
				kind: "presentation",
			},
			account: mount.account()?.clone(),
		});

		// 2. what is asked of them
		mount.verb(Verb::read::<GoogleSlidesList>("google_slides/list"));
		mount.verb(Verb::read::<GoogleSlidesRead>(
			"google_slides/read/:presentation",
		));
		mount.verb(Verb::read::<GoogleSlidesPicture>(
			"google_slides/picture/:presentation/:slide",
		));
		mount.verb(
			Verb::write::<GoogleSlidesCreate>("google_slides/create")
				.shows(GoogleSlidesCreate::describe),
		);
		mount.verb(
			Verb::shared::<GoogleSlidesCopy>(
				"google_slides/copy/:presentation",
			)
			.shows(GoogleSlidesCopy::describe),
		);
		mount.verb(
			Verb::shared::<GoogleSlidesAdd>("google_slides/add/:presentation")
				.shows(GoogleSlidesAdd::describe),
		);
		mount.verb(
			Verb::shared::<GoogleSlidesReplace>(
				"google_slides/replace/:presentation",
			)
			.shows(GoogleSlidesReplace::describe),
		);
		mount.verb(
			Verb::shared::<GoogleSlidesNotes>(
				"google_slides/notes/:presentation/:slide",
			)
			.shows(GoogleSlidesNotes::describe),
		);
		OK
	}
}
