//! [`GoogleDrive`], the tag.
use super::api::*;
use super::drive::*;
use super::feed::*;
use super::hook::*;
use super::lock::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The files of a [`GoogleAccount`], on [`FileDrive`].
///
/// ```bsx
/// <GoogleDrive account=$entity:office verbs=["files", "files/create"]
/// 	watch=["files"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleDrive>)]
pub struct GoogleDrive {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `files` for what changes of all the account reaches.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask what changed, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl GoogleDrive {
	const ALL: &'static str = "https://www.googleapis.com/auth/drive";
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/drive.readonly";
	const METADATA: &'static str =
		"https://www.googleapis.com/auth/drive.metadata";
	const METADATA_READONLY: &'static str =
		"https://www.googleapis.com/auth/drive.metadata.readonly";
	/// Only what this app made, or a person opened with it.
	const FILE: &'static str = "https://www.googleapis.com/auth/drive.file";
}

impl ProductTag for GoogleDrive {
	const ID: &'static str = "google_drive";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// As the discovery document lists them for each method. `drive.file` does
	/// for each and shows only part of a drive, so it is granted by whoever
	/// means that and never asked for.
	fn scopes() -> Vec<ScopeNeed> {
		let look: &[&[&str]] = &[
			&[Self::METADATA_READONLY],
			&[Self::METADATA],
			&[Self::READONLY],
			&[Self::ALL],
			&[Self::FILE],
		];
		let read: &[&[&str]] =
			&[&[Self::READONLY], &[Self::ALL], &[Self::FILE]];
		let change: &[&[&str]] = &[&[Self::ALL], &[Self::FILE]];
		[
			("files/get", look),
			("files/list", look),
			("files/find", look),
			// by what it holds, and not by name alone
			("files/search", read),
			("files/read", read),
			("files/export", read),
			("files/create", change),
			("files/create-folder", change),
			("files/replace", change),
			("files/trash", change),
			("files/move", change),
			("watch/files", look),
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
		mount.vendor::<GoogleAccount>()?;
		let api = mount.api(
			Url::parse("https://www.googleapis.com/")?,
			Audience::Account,
			GoogleReader,
		)?;
		// the 325,000 units a minute that one person has, a listing being 100
		let api = DriveApi {
			api: mount.paced(api, Pace {
				at_once: 20,
				per_minute: 3_000,
				..Pace::UNLIMITED
			})?,
		};
		mount.contract(FileDrive::new(GoogleDriveFiles {
			api: api.clone(),
			lock: DriveLock::new(api.clone()),
		}))?;
		mount.hook(GoogleDriveHook::new(&api));
		mount.feed(GoogleDriveFeed {
			api,
			scope: FeedScope::Account(mount.account()?.clone()),
		});
		OK
	}
}
