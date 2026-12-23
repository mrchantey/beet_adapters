//! [`SalesforceClient`], what the contacts and their feed share.
use crate::prelude::*;
use crate::soql::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The API as one user of an org asks it.
#[derive(Debug, Clone)]
pub(crate) struct SalesforceClient {
	pub api: ApiClient,
	pub account: VendorAccount,
}

impl ProductProvider for SalesforceClient {
	fn id(&self) -> &'static str { Salesforce::ID }
	fn describe(&self) -> String {
		format!("salesforce {}", self.account.name())
	}
}

impl SalesforceClient {
	/// The version these types are written from, of which
	/// [each](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/api_rest_eol.htm)
	/// is supported for three years at least.
	pub const VERSION: &'static str = "v67.0";

	/// Whether Salesforce refused with this kind.
	pub fn is_failure(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// An error of Salesforce's own kind for what was never sent, or for an
	/// answer that lacks what was asked.
	pub fn invalid(
		action: &str,
		field: Option<SmolStr>,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Salesforce::ID.into(),
			action: action.into(),
			failure: ApiFailure {
				field,
				..ApiFailure::new(ApiFailureKind::Invalid, message)
			},
		}
		.into()
	}

	/// What `query` finds, and where to go on.
	///
	/// Each page is asked for from the last id of the one before and not by a
	/// query locator, so one record that changes meanwhile moves no other, and
	/// no page lapses.
	pub async fn query<T: WireRecord>(
		api: &ApiClient,
		action: &'static str,
		query: Soql,
	) -> Result<(Vec<T>, Option<PageCursor>)> {
		let path = match query.with_deleted {
			true => "queryAll",
			false => "query",
		};
		let request = Request::get(path).with_param("q", &query.to_string());
		let found = api
			.send(action, request, Resend::Safe)
			.await?
			.json::<WireRecords<T>>()?;
		// fewer than were asked for may come and be said not to be all
		let next = (!found.done || found.records.len() >= query.limit())
			.then(|| found.records.last())
			.flatten()
			.map(|last| PageCursor::new(last.id().clone()));
		(found.records, next).xok()
	}

	/// The user, by the
	/// [list](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/dome_discoveryresource.htm)
	/// of what the API holds, which is the one thing naming them that asks for
	/// no scope of its own.
	pub fn identity(api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let action = "read user";
			// 1. `https://<domain>/id/<org>/<user>`
			let resources = api
				.send(action, Request::get(""), Resend::Safe)
				.await?
				.json::<WireResources>()?;
			let mut ids = resources.identity.rsplit('/').map(str::trim);
			let (Some(user), Some(org)) = (ids.next(), ids.next()) else {
				return Err(Self::invalid(action, None, "it names no user"));
			};
			// 2. what they are called
			let query = Soql::new("Id, Name", "User", 1).equal("Id", user);
			let (users, _) =
				Self::query::<WireNamed>(&api, action, query).await?;
			VendorAccountIdentity {
				// a sandbox holds copies of the users of its org
				id: Some(format!("{org}-{user}").into()),
				name: users.into_iter().next().and_then(|user| user.name),
			}
			.xok()
		})
	}
}
