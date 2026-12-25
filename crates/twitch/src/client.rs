//! [`TwitchClient`], the requests more than one part of the adapter makes.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// One user of Twitch, who [`Twitch`] acts as.
#[derive(Clone, Component)]
pub struct TwitchClient {
	api: ApiClient,
	/// The same, held to the pace of a [chat](https://dev.twitch.tv/docs/chat).
	pub(crate) chat: ApiClient,
	pub(crate) account: VendorAccount,
	/// Who the token was last found to be of, and when.
	known: Arc<Mutex<Option<(Timestamp, TwitchSelf)>>>,
}

/// Whose token it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TwitchSelf {
	pub id: SmolStr,
	pub login: SmolStr,
}

impl ProductProvider for TwitchClient {
	fn id(&self) -> &'static str { Twitch::ID }
	fn describe(&self) -> String { format!("twitch {}", self.account.name()) }
}

impl TwitchClient {
	/// How often a token kept is to be
	/// [validated](https://dev.twitch.tv/docs/authentication/validate-tokens).
	const VALIDATED: Duration = Duration::from_secs(60 * 60);
	/// The most items on a page of most listings.
	pub(crate) const PAGE: &'static str = "100";

	pub(crate) fn new(
		api: ApiClient,
		chat: ApiClient,
		account: VendorAccount,
	) -> Self {
		Self {
			api,
			chat,
			account,
			known: default(),
		}
	}

	/// How a write that lands on the same thing is sent again. It is no read,
	/// so an answer that will not read leaves its outcome unknown.
	pub(crate) fn repeatable() -> Resend {
		Resend::Keyed {
			until: Timestamp::now() + Duration::from_secs(60),
		}
	}

	/// Whose token it is, validated on the first call and an hour after each.
	///
	/// "Apps must validate the OAuth token when the app starts and on an hourly
	/// basis" ([Validating tokens](https://dev.twitch.tv/docs/authentication/validate-tokens)).
	/// One that cannot be for now, ie while Twitch is down, stops nothing.
	pub(crate) async fn me(&self) -> Result<TwitchSelf> {
		let known = self.known().clone();
		if let Some((validated, me)) = &known
			&& Timestamp::now() < *validated + Self::VALIDATED
		{
			return me.clone().xok();
		}
		match (self.account.check().await, known) {
			(Ok(found), _) => {
				let (Some(id), Some(login)) = (found.id, found.name) else {
					bevybail!("Twitch names nobody for this token");
				};
				let me = TwitchSelf { id, login };
				*self.known() = Some((Timestamp::now(), me.clone()));
				me.xok()
			}
			(Err(err), Some((_, me))) if Self::is_passing(&err) => {
				debug!("the token of Twitch was not validated: {err}");
				me.xok()
			}
			(Err(err), _) => Err(err),
		}
	}

	fn known(
		&self,
	) -> std::sync::MutexGuard<'_, Option<(Timestamp, TwitchSelf)>> {
		self.known.lock().unwrap_or_else(PoisonError::into_inner)
	}

	/// Have the token validated by the next call.
	#[cfg(test)]
	pub(crate) fn expire(&self) {
		if let Some((validated, _)) = self.known().as_mut() {
			*validated = Timestamp::UNIX_EPOCH;
		}
	}

	fn is_passing(err: &BevyError) -> bool {
		Self::kind(err).is_some_and(|kind| {
			matches!(
				kind,
				ApiFailureKind::Unavailable | ApiFailureKind::Throttled
			)
		})
	}

	/// Which refusal `err` is, `None` for no answer of Twitch's.
	pub(crate) fn kind(err: &BevyError) -> Option<ApiFailureKind> {
		err.downcast_ref::<ApiError>().map(|err| err.failure.kind)
	}

	/// Ask, by a token validated within the hour.
	pub(crate) async fn request(
		&self,
		action: &'static str,
		request: Request,
		resend: Resend,
	) -> Result<ApiResponse> {
		self.me().await?;
		self.api.send(action, request, resend).await
	}

	/// What a read answers, an item for each it finds.
	pub(crate) async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<WireList<T>> {
		self.request(action, request, Resend::Safe).await?.json()
	}

	/// A page of the listing `request` asks for, of a hundred at the most.
	///
	/// A page may hold fewer than asked for with more to come, and the last is
	/// one that names no cursor ([Guide](https://dev.twitch.tv/docs/api/guide)).
	pub(crate) async fn page<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		page: Option<&PageCursor>,
	) -> Result<Paged<T>> {
		let request = Self::paged(request, Self::PAGE, page);
		self.read(action, request).await.map(WireList::paged)
	}

	/// `request` for the page `page` of `first` items.
	pub(crate) fn paged(
		request: Request,
		first: &str,
		page: Option<&PageCursor>,
	) -> Request {
		let request = request.with_param("first", first);
		match page {
			Some(page) => request.with_param("after", page.as_str()),
			None => request,
		}
	}

	/// What an act answers of the one thing it made or changed.
	pub(crate) async fn made<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		resend: Resend,
	) -> Result<T> {
		self.request(action, request, resend)
			.await?
			.json::<WireList<T>>()?
			.data
			.into_iter()
			.next()
			.ok_or_else(|| {
				self.error(
					action,
					ApiFailureKind::OutcomeUnknown,
					"it was accepted, and the answer names nothing",
				)
			})
	}

	/// The error of a call that cannot be made, or was not answered as it
	/// should be.
	pub(crate) fn error(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Twitch::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// Acts by token, their receipts kept beside `caller`.
	pub(crate) fn receipts(&self, caller: &AsyncEntity) -> CallReceipts {
		CallReceipts::nearest(caller.clone(), Twitch::ID, self.account.name())
	}

	/// Those called `logins`, a hundred at the most, in no order and one there
	/// is not left out
	/// ([Get Users](https://dev.twitch.tv/docs/api/reference/users#get-users)).
	pub(crate) async fn users(
		&self,
		logins: &[SmolStr],
	) -> Result<Vec<WireUser>> {
		// none given would answer the user
		if logins.is_empty() {
			return Vec::new().xok();
		}
		let mut request = Request::get("users");
		for login in logins {
			request = request.with_param("login", login);
		}
		self.read("get users", request).await?.data.xok()
	}

	/// The user whose channel a param names, the account's own for `None`.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where there is nobody.
	pub(crate) async fn channel_id(
		&self,
		channel: Option<&TwitchLogin>,
	) -> Result<SmolStr> {
		let Some(channel) = channel else {
			return self.me().await?.id.xok();
		};
		self.find_user(channel)
			.await?
			.map(|user| user.user().id)
			.ok_or_else(|| {
				self.error(
					"get users",
					ApiFailureKind::NotFound,
					format!("nobody at Twitch is called `{channel}`"),
				)
			})
	}

	pub(crate) async fn find_user(
		&self,
		login: &TwitchLogin,
	) -> Result<Option<WireUser>> {
		self.users(&[login.as_str().into()])
			.await?
			.into_iter()
			.next()
			.xok()
	}

	/// The category called `name`, which "must exactly match"
	/// ([Get Games](https://dev.twitch.tv/docs/api/reference/games#get-games)).
	pub(crate) async fn category(&self, name: &str) -> Result<TwitchCategory> {
		let request = Request::get("games").with_param("name", name);
		self.read::<TwitchCategory>("get games", request)
			.await?
			.data
			.into_iter()
			.next()
			.ok_or_else(|| {
				self.error(
					"get games",
					ApiFailureKind::NotFound,
					format!(
						"no category is called `{name}`: look for it in \
						 `twitch/categories`"
					),
				)
			})
	}
}

impl<T> WireList<T> {
	pub fn paged(self) -> Paged<T> {
		Paged {
			items: self.data,
			next: self
				.pagination
				.cursor
				.filter(|cursor| !cursor.is_empty())
				.map(PageCursor::new),
		}
	}
}

/// What the address of a channel ends with, ie `beetmania` of
/// `https://www.twitch.tv/beetmania`.
#[derive(
	Debug,
	Clone,
	PartialEq,
	Eq,
	Hash,
	Reflect,
	Serialize,
	Deserialize,
	StringPrimitive,
)]
#[serde(try_from = "SmolStr", into = "SmolStr")]
pub struct TwitchLogin(SmolStr);

impl TwitchLogin {
	/// A login, with or without the `@` or the address before it.
	///
	/// # Errors
	/// Errors where it holds what no login does, a letter, a number and `_`
	/// being all there is in one.
	pub fn parse(text: &str) -> Result<Self> {
		let login = text.trim();
		let login = login.strip_prefix("https://").unwrap_or(login);
		let login = login.strip_prefix("www.").unwrap_or(login);
		let login = login.strip_prefix("twitch.tv/").unwrap_or(login);
		let login = login.strip_prefix('@').unwrap_or(login);
		let login = login.trim_end_matches('/');
		let is_login = !login.is_empty()
			&& login
				.chars()
				.all(|char| char.is_ascii_alphanumeric() || char == '_');
		match is_login {
			true => Self(login.to_ascii_lowercase().into()).xok(),
			false => {
				bevybail!("`{text}` is no channel of Twitch's, ie `beetmania`")
			}
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn reads_a_login() {
		for text in [
			"beet_mania",
			"@Beet_Mania",
			"https://www.twitch.tv/beet_mania",
			"twitch.tv/beet_mania/",
		] {
			TwitchLogin::parse(text)
				.unwrap()
				.as_str()
				.xpect_eq("beet_mania");
		}
		for text in ["", "beet mania", "https://example.com/beet", "a&b=c"] {
			TwitchLogin::parse(text).xpect_err();
		}
	}
}
