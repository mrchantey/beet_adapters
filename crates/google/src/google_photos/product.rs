//! [`GooglePhotos`], the tag.
use super::client::*;
use super::reader::*;
use super::verbs::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The Google Photos of a [`GoogleAccount`]: the pictures its owner picks, and
/// those uploaded here with the albums made for them. Google lets no product
/// read the rest.
///
/// ```bsx
/// <GooglePhotos account=$entity:office
/// 	verbs=["google_photos/pick", "google_photos/session",
/// 		"google_photos/picked", "google_photos/picked-file"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GooglePhotos>)]
pub struct GooglePhotos {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl GooglePhotos {
	/// Sessions, and what was picked in them.
	const PICKER: &'static str =
		"https://www.googleapis.com/auth/photospicker.mediaitems.readonly";
	/// Uploading, making an album and adding to it.
	const APPEND: &'static str =
		"https://www.googleapis.com/auth/photoslibrary.appendonly";
	/// Reading what was made here.
	const READ: &'static str =
		"https://www.googleapis.com/auth/photoslibrary.readonly.appcreateddata";
	/// A few at once, Google's own limits being by the day or far past any one
	/// person's use
	/// (<https://developers.google.com/photos/overview/api-limits-quotas>).
	const PACE: Pace = Pace {
		at_once: 4,
		..Pace::UNLIMITED
	};
	/// One write after another
	/// (<https://developers.google.com/photos/library/guides/upload-media>).
	const WRITE_PACE: Pace = Pace {
		at_once: 1,
		..Pace::UNLIMITED
	};
	/// Google asks for a second between attempts and thirty after a throttle,
	/// which [`GooglePhotosReader`] names, so few of them
	/// (<https://developers.google.com/photos/overview/best-practices>).
	fn backoff() -> Backoff {
		Backoff::new(4, Duration::from_secs(1), Duration::from_secs(8))
	}
}

impl ProductTag for GooglePhotos {
	const ID: &'static str = "google_photos";

	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }

	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	fn scopes() -> Vec<ScopeNeed> {
		[
			("google_photos/pick", &[Self::PICKER][..]),
			("google_photos/session", &[Self::PICKER]),
			("google_photos/picked", &[Self::PICKER]),
			("google_photos/picked-file", &[Self::PICKER]),
			("google_photos/end-session", &[Self::PICKER]),
			("google_photos/upload", &[Self::APPEND]),
			("google_photos/uploads", &[Self::READ]),
			("google_photos/uploaded-file", &[Self::READ]),
			("google_photos/albums", &[Self::READ]),
			// each reads the album too, to tell of it
			("google_photos/create-album", &[Self::APPEND, Self::READ]),
			("google_photos/add-to-album", &[Self::APPEND, Self::READ]),
		]
		.into_iter()
		.map(|(used_by, scopes)| ScopeNeed {
			used_by,
			any_of: vec![scopes.iter().copied().collect()],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. a client for each of its hosts, and one for what must take turns
		mount.vendor::<GoogleAccount>()?;
		let api = |mount: &ProductMount, base| {
			GoogleAccount::client_read_by(mount, base, GooglePhotosReader)
				.map(|api| api.with_backoff(Self::backoff()))
		};
		let library = api(mount, GooglePhotosClient::LIBRARY)?;
		let client = GooglePhotosClient {
			picker: mount
				.paced(api(mount, GooglePhotosClient::PICKER)?, Self::PACE)?,
			files: mount
				.paced(api(mount, GooglePhotosClient::FILES)?, Self::PACE)?,
			library: mount.paced(library.clone(), Self::PACE)?,
			writes: mount.paced(library, Self::WRITE_PACE)?,
			account: mount.account()?.clone(),
		};
		mount.own(client);
		for verb in [
			// 2. what a person picks
			Verb::write::<GooglePhotosPick>("google_photos/pick")
				.shows(GooglePhotosPick::describe),
			Verb::read::<GooglePhotosSession>("google_photos/session/:session"),
			Verb::read::<GooglePhotosPicked>("google_photos/picked/:session"),
			Verb::read::<GooglePhotosPickedFile>(
				"google_photos/picked-file/:session/:photo",
			),
			Verb::write::<GooglePhotosEndSession>(
				"google_photos/end-session/:session",
			),
			// 3. what is uploaded here
			Verb::write::<GooglePhotosUpload>("google_photos/upload")
				.shows(GooglePhotosUpload::describe),
			Verb::read::<GooglePhotosUploads>("google_photos/uploads"),
			Verb::read::<GooglePhotosUploadedFile>(
				"google_photos/uploaded-file/:photo",
			),
			// 4. its albums, one of which its owner may have shared
			Verb::read::<GooglePhotosAlbums>("google_photos/albums"),
			Verb::write::<GooglePhotosCreateAlbum>(
				"google_photos/create-album",
			)
			.shows(GooglePhotosCreateAlbum::describe),
			Verb::shared::<GooglePhotosAddToAlbum>(
				"google_photos/add-to-album",
			)
			.shows(GooglePhotosAddToAlbum::describe),
		] {
			mount.verb(verb);
		}
		OK
	}
}
