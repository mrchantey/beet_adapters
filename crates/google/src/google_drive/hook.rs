//! [`GoogleDriveHook`], what Google posts when a drive changes.
use super::api::*;
use super::feed::*;
use crate::channel::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// Wakes the feed, a delivery saying that something changed and never what
/// ([Push notifications](https://developers.google.com/workspace/drive/api/guides/push)).
pub(super) struct GoogleDriveHook {
	channel: GoogleChannel,
}

impl GoogleDriveHook {
	pub fn new(api: &DriveApi) -> Self {
		Self {
			channel: GoogleChannel {
				api: api.api.clone(),
				stop: DriveApi::path(["channels", "stop"]),
				watch: vec![
					DriveApi::path(["changes", "watch"])
						.with_param("supportsAllDrives", "true")
						.with_param("includeItemsFromAllDrives", "true"),
				],
				start: Some(GoogleDriveFeed::start_path()),
			},
		}
	}
}

impl ProductProvider for GoogleDriveHook {
	fn id(&self) -> &'static str { "google_drive" }
	fn describe(&self) -> String { "google drive push notifications".into() }
}

impl ChangeHook for GoogleDriveHook {
	fn resources(&self) -> Vec<SmolStr> {
		vec![GoogleDriveFeed::RESOURCE.into()]
	}

	fn proof(&self, minted: StoredSecret) -> HookProof {
		GoogleChannel::proof(minted)
	}

	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move { GoogleChannel::read(&parts, &body).xok() })
	}

	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let channel = self.channel.clone();
		Box::pin(async move { channel.open(&url, minted).await })
	}

	fn unregister(&self, url: Url) -> Reply {
		let channel = self.channel.clone();
		Box::pin(async move { channel.close(&url).await })
	}
}
