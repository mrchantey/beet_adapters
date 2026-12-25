//! [`MatrixClient`], a homeserver's client-server API.
use beet::prelude::*;

/// One account's
/// [client-server API](https://spec.matrix.org/latest/client-server-api/), found
/// on the tag of its [`Matrix`](crate::prelude::Matrix) by a route wanting a
/// call no contract has.
///
/// ```no_run
/// # use beet::prelude::*;
/// # use beet_adapters_matrix::prelude::*;
/// # async fn react(matrix: MatrixClient, room: &str, event: &str) -> Result {
/// let request = Request::put(matrix.client_url("v3", &[
/// 	"rooms", room, "send", "m.reaction", "a-key-of-my-own",
/// ]))
/// .with_json_body(&serde_json::json!({ "m.relates_to": {
/// 	"rel_type": "m.annotation", "event_id": event, "key": "👍",
/// }}))?;
/// matrix.call::<serde_json::Value>("react", request, Resend::Safe).await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Component)]
pub struct MatrixClient {
	api: ApiClient,
	base: Url,
}

impl MatrixClient {
	pub fn new(api: ApiClient, base: Url) -> Self { Self { api, base } }

	/// The address of a call, each segment whole whatever it holds, ie a room's
	/// id.
	pub fn client_url(&self, version: &str, segments: &[&str]) -> Url {
		self.url(&["_matrix", "client", version], segments)
	}

	/// The address of a call to the content repository.
	pub(crate) fn media_url(&self, segments: &[&str]) -> Url {
		self.url(&["_matrix", "media", "v3"], segments)
	}

	fn url(&self, root: &[&str], segments: &[&str]) -> Url {
		root.iter()
			.chain(segments)
			.fold(self.base.clone(), |url, segment| url.push(*segment))
	}

	/// Send `request`, `action` naming it in an error.
	///
	/// # Errors
	/// Errors with an [`ApiError`] where the homeserver refuses, its message
	/// the homeserver's own.
	pub async fn call<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
		resend: Resend,
	) -> Result<T> {
		self.send(action, request, resend).await?.json::<T>()
	}

	/// Send a write that says nothing back, and lands on the same however often
	/// it is sent.
	pub(crate) async fn settle(
		&self,
		action: &str,
		request: Request,
	) -> Result {
		self.send(action, request, Resend::Safe).await?;
		OK
	}

	/// Send `request` for its answer as it comes, ie a file.
	pub(crate) async fn send(
		&self,
		action: &str,
		request: Request,
		resend: Resend,
	) -> Result<ApiResponse> {
		self.api.send(action, request, resend).await
	}

	/// Whose token it is, ie `@garden:example.org`.
	pub async fn user_id(&self) -> Result<SmolStr> {
		#[derive(Deserialize)]
		struct WhoAmI {
			user_id: SmolStr,
		}
		let request =
			Request::get(self.client_url("v3", &["account", "whoami"]));
		self.call::<WhoAmI>("whoami", request, Resend::Safe)
			.await?
			.user_id
			.xok()
	}

	/// What a person calls themselves, `None` where they have not said or the
	/// server will not, by
	/// <https://spec.matrix.org/latest/client-server-api/#get_matrixclientv3profileuserid>.
	pub async fn display_name(&self, user_id: &str) -> Result<Option<SmolStr>> {
		#[derive(Deserialize)]
		struct Profile {
			#[serde(default)]
			displayname: Option<SmolStr>,
		}
		let request =
			Request::get(self.client_url("v3", &["profile", user_id]));
		let found = self
			.call::<Profile>("profile", request, Resend::Safe)
			.await
			.map(|profile| profile.displayname);
		match found {
			Err(err)
				if Self::is_absent(&err)
					|| Self::is_kind(&err, ApiFailureKind::Forbidden) =>
			{
				None.xok()
			}
			found => found?.filter(|name| !name.trim().is_empty()).xok(),
		}
	}

	/// Whether `err` is that there is no such thing.
	pub(crate) fn is_absent(err: &BevyError) -> bool {
		Self::is_kind(err, ApiFailureKind::NotFound)
	}

	pub(crate) fn is_kind(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}
}
