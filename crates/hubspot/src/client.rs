//! [`HubSpotClient`], what every contract asks of an account.
use crate::prelude::*;
use crate::properties::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;

/// The API as one account asks it, whose contracts are reached by their
/// handles.
#[derive(Debug, Clone)]
pub(crate) struct HubSpotClient {
	pub api: ApiClient,
	pub account: VendorAccount,
	/// The account's own contact properties as last read, and when that was.
	pub held: Arc<Mutex<Option<(Timestamp, Arc<CustomProperties>)>>>,
}

impl ProductProvider for HubSpotClient {
	fn id(&self) -> &'static str { HubSpot::ID }
	fn describe(&self) -> String { format!("hubspot {}", self.account.name()) }
}

impl HubSpotClient {
	/// The one [version](https://developers.hubspot.com/docs/developer-tooling/platform/versioning)
	/// these types are written from, served for 18 months from its release.
	const VERSION: &'static str = "2026-09";

	/// The most contacts a listing answers and a batch reads.
	pub const PAGE: usize = 100;

	pub fn new(api: ApiClient, account: VendorAccount) -> Self {
		Self {
			api,
			account,
			held: default(),
		}
	}

	/// `api/version/segment/..`, each segment escaped.
	pub fn path(api: &str, segments: &[&str]) -> Result<Url> {
		segments
			.iter()
			.fold(Url::parse(api)?.push(Self::VERSION), |url, segment| {
				url.push(*segment)
			})
			.xok()
	}

	/// An address as HubSpot keeps one, in lower case.
	pub fn address(email: &str) -> SmolStr {
		email.trim().to_lowercase().into()
	}

	/// Whether HubSpot refused with this kind.
	pub fn is_failure(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// `None` for what is not there.
	pub fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			answer => answer.map(Some),
		}
	}

	/// An error of HubSpot's own kind for what was never sent, or for an answer
	/// that lacks what was asked.
	pub fn invalid(
		action: &str,
		field: Option<SmolStr>,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: HubSpot::ID.into(),
			action: action.into(),
			failure: ApiFailure {
				field,
				..ApiFailure::new(ApiFailureKind::Invalid, message)
			},
		}
		.into()
	}
}
