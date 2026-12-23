//! [`DropboxClient`], what the files and their feed share.
use crate::prelude::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// The API as one person asks it: of routes that take and answer JSON, and of
/// those that take or answer a file
/// ([Request and response formats](https://docs.dropboxapi.com/dropbox-api/docs/technical-reference/request-response-formats)).
#[derive(Clone)]
pub(crate) struct DropboxClient {
	api: ApiClient,
	content: ApiClient,
	/// Handed no credential, waiting on a cursor needing none.
	notify: ApiClient,
	account: VendorAccount,
	/// The namespace paths are from, none where it is the person's own.
	root: Option<TeamRoot>,
}

/// The space of a person's team, asked for once and again where it moved.
#[derive(Default, Clone)]
struct TeamRoot(Arc<Mutex<Option<SmolStr>>>);

impl TeamRoot {
	fn get(&self) -> Option<SmolStr> { self.state().clone() }
	fn set(&self, root: Option<SmolStr>) { *self.state() = root; }
	fn state(&self) -> std::sync::MutexGuard<'_, Option<SmolStr>> {
		self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

impl DropboxClient {
	pub const API: &'static str = "https://api.dropboxapi.com/2/";
	const CONTENT: &'static str = "https://content.dropboxapi.com/2/";
	const NOTIFY: &'static str = "https://notify.dropboxapi.com/2/";
	/// The scope of what names the account.
	pub const ACCOUNT: &'static str = "account_info.read";
	/// How many are asked for at once, no number being published.
	pub const AT_ONCE: usize = 4;

	pub fn new(mount: &ProductMount, team_space: bool) -> Result<Self> {
		let api = |base: &str| {
			mount.api(Url::parse(base)?, Audience::Account, DropboxReader)
		};
		Self {
			api: api(Self::API)?,
			content: api(Self::CONTENT)?,
			notify: mount.open_api(Url::parse(Self::NOTIFY)?, DropboxReader)?,
			account: mount.account()?.clone(),
			root: team_space.then(TeamRoot::default),
		}
		.xok()
	}

	pub fn describe(&self) -> String {
		let whose = match self.root {
			Some(_) => "the team space",
			None => "the files",
		};
		format!("{whose} of dropbox {}", self.account.name())
	}

	pub async fn current_account(api: &ApiClient) -> Result<WireAccount> {
		// one that takes nothing takes `null`
		let request = Request::post("users/get_current_account")
			.with_json_body(&Json::Null)?;
		api.send("get account", request, Resend::Safe).await?.json()
	}

	/// The account, and the namespace its paths are from where that is not its
	/// own.
	pub async fn scope(&self) -> Result<SmolStr> {
		let account = Self::current_account(&self.api).await?;
		match self.root {
			Some(_) => format!(
				"{}@{}",
				account.account_id, account.root_info.root_namespace_id
			)
			.into(),
			None => account.account_id,
		}
		.xok()
	}

	/// `request`, its paths from the team's space where that is asked for
	/// ([Path root](https://docs.dropboxapi.com/dropbox-api/docs/technical-reference/path-root-header-modes)).
	async fn rooted(&self, request: Request) -> Result<Request> {
		let Some(kept) = &self.root else {
			return request.xok();
		};
		let root = match kept.get() {
			Some(root) => root,
			None => {
				let account = Self::current_account(&self.api).await?;
				let root = account.root_info.root_namespace_id;
				kept.set(Some(root.clone()));
				root
			}
		};
		let root = json!({ ".tag": "root", "root": root });
		request
			.with_header_raw("Dropbox-API-Path-Root", &Self::header(&root))
			.xok()
	}

	async fn send(
		&self,
		api: &ApiClient,
		action: &str,
		request: Request,
		resend: Resend,
	) -> Result<ApiResponse> {
		let request = self.rooted(request).await?;
		let answer = api.send(action, request, resend).await;
		// they joined or left a team, so the next call asks where they are
		if let (Some(root), Err(err)) = (&self.root, &answer)
			&& Self::code(err).starts_with("invalid_root")
		{
			root.set(None);
		}
		answer
	}

	/// Ask `route` of `arg`.
	pub async fn ask(
		&self,
		action: &str,
		route: &str,
		arg: &Json,
		resend: Resend,
	) -> Result<ApiResponse> {
		let request = Request::post(route).with_json_body(arg)?;
		self.send(&self.api, action, request, resend).await
	}

	/// What `route` answers, asked for as often as it takes.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &str,
		route: &str,
		arg: Json,
	) -> Result<T> {
		self.ask(action, route, &arg, Resend::Safe).await?.json()
	}

	/// Ask a route that takes or answers a file, `arg` being in a header.
	pub async fn content(
		&self,
		action: &str,
		route: &str,
		arg: &Json,
		body: Option<Bytes>,
		resend: Resend,
	) -> Result<ApiResponse> {
		let mut request = Request::post(route)
			.with_header_raw("Dropbox-API-Arg", &Self::header(arg));
		if let Some(body) = body {
			request =
				request.with_content_type(MediaType::Bytes).with_body(body);
		}
		self.send(&self.content, action, request, resend).await
	}

	/// Wait for a change past `cursor`, for half a minute and as much as a
	/// minute and a half more.
	pub async fn wait(&self, cursor: &str) -> Result<WireWaited> {
		let arg = json!({ "cursor": cursor, "timeout": 30 });
		let request =
			Request::post("files/list_folder/longpoll").with_json_body(&arg)?;
		self.notify
			.send("wait for changes", request, Resend::Safe)
			.await?
			.json()
	}

	/// What there is at a path or of an id, `None` where there is nothing.
	pub async fn find(&self, path: &str) -> Result<Option<WireItem>> {
		match self.get(path).await {
			Ok(item) => item.xsome().xok(),
			Err(err) if Self::is(&err, ApiFailureKind::NotFound) => None.xok(),
			Err(err) => Err(err),
		}
	}

	pub async fn get(&self, path: &str) -> Result<WireItem> {
		let arg = json!({ "path": path });
		self.read("get metadata", "files/get_metadata", arg).await
	}

	/// JSON [as a header holds it](https://docs.dropboxapi.com/dropbox-api/docs/technical-reference/json-encoding),
	/// all but ASCII escaped.
	fn header(arg: &Json) -> String {
		arg.to_string()
			.encode_utf16()
			.map(|unit| match unit {
				0x20..=0x7e => char::from(unit as u8).to_string(),
				unit => format!("\\u{unit:04x}"),
			})
			.collect()
	}

	pub fn failure(
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Dropbox::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// Whether Dropbox refused with this kind.
	pub fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// The tags of a refusal, empty for an error of another kind.
	pub fn code(err: &BevyError) -> &str {
		err.downcast_ref::<ApiError>()
			.map(|err| err.failure.code.as_str())
			.unwrap_or_default()
	}

	/// A future that is `Send` on every target, a js timer being polled only
	/// on the thread that made it.
	pub async fn sleep(duration: Duration) {
		let wait = time_ext::sleep(duration);
		#[cfg(target_arch = "wasm32")]
		let wait = beet::exports::SendWrapper::new(wait);
		wait.await;
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// By the page's own example, and one past what two bytes hold.
	#[beet::test]
	fn a_header_holds_any_name() {
		DropboxClient::header(&json!({ "field": "some_üñîcødé_and_\u{7f}" }))
			.xpect_eq(
				r#"{"field":"some_\u00fc\u00f1\u00eec\u00f8d\u00e9_and_\u007f"}"#,
			);
		DropboxClient::header(&json!("🌻")).xpect_eq(r#""\ud83c\udf3b""#);
	}
}
