//! [`SteamClient`], the Web API as one account asks it.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;
use std::sync::Arc;
use std::sync::OnceLock;

/// What a [`Steam`] asks through, shared by its verbs and its feeds.
#[derive(Debug, Clone, Component)]
pub(crate) struct SteamClient {
	pub api: ApiClient,
	/// The name of its account, for an error to say.
	account: SmolStr,
	/// Whom the account is of, as its tag has them.
	person: SmolStr,
	/// The same by id, once it was found.
	found: Arc<OnceLock<SmolStr>>,
}

impl ProductProvider for SteamClient {
	fn id(&self) -> &'static str { Steam::ID }
	fn describe(&self) -> String {
		format!("`{}` on Steam as `{}`", self.person, self.account)
	}
}

impl SteamClient {
	/// The most people
	/// [one request](https://partner.steamgames.com/doc/webapi/ISteamUser#GetPlayerSummaries)
	/// may name.
	const MOST_PEOPLE: usize = 100;
	/// How many digits the id of a person has, a client's word.
	const ID_DIGITS: usize = 17;
	/// `success` where nobody has a name, a client's word.
	const NO_MATCH: u32 = 42;

	pub fn new(api: ApiClient, account: &SteamAccount) -> Self {
		Self {
			api,
			account: account.name.clone(),
			person: account.person.trim().into(),
			found: default(),
		}
	}

	fn error(
		&self,
		action: &str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Steam::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	async fn get<T: DeserializeOwned>(
		&self,
		action: &str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// Ask a [service](https://partner.steamgames.com/doc/webapi/IPlayerService),
	/// whose methods "should be called with the input_json parameter".
	async fn get_service<T: DeserializeOwned>(
		&self,
		action: &str,
		path: &str,
		input: serde_json::Value,
	) -> Result<T> {
		let request =
			Request::get(path).with_param("input_json", &input.to_string());
		self.get::<WireAnswer<T>>(action, request)
			.await?
			.response
			.xok()
	}

	// ---- who ----

	/// The id of `person`, or of the account's own for `None`.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::NotFound`] where nobody has the name.
	async fn person(&self, person: Option<&str>) -> Result<SmolStr> {
		let Some(person) = person else {
			if let Some(found) = self.found.get() {
				return found.clone().xok();
			}
			let found = self.resolve(&self.person).await?;
			return self.found.get_or_init(|| found).clone().xok();
		};
		self.resolve(person.trim()).await
	}

	/// By `ISteamUser/ResolveVanityURL`, but where `person` is an id already.
	async fn resolve(&self, person: &str) -> Result<SmolStr> {
		if person.len() == Self::ID_DIGITS
			&& person.bytes().all(|byte| byte.is_ascii_digit())
		{
			return SmolStr::from(person).xok();
		}
		let action = "find person";
		let missing = |kind| {
			let message = format!("nobody on Steam is named `{person}`");
			self.error(action, kind, message)
		};
		if person.is_empty() {
			return Err(missing(ApiFailureKind::Invalid));
		}
		let request = Request::get("ISteamUser/ResolveVanityURL/v1/")
			.with_param("vanityurl", person);
		let found = self
			.get::<WireAnswer<WireResolved>>(action, request)
			.await?
			.response;
		match (found.success, found.steamid.is_empty()) {
			(1, false) => found.steamid.xok(),
			(Self::NO_MATCH, _) => Err(missing(ApiFailureKind::NotFound)),
			(code, _) => Err(self.error(
				action,
				ApiFailureKind::Unknown,
				format!("Steam answered {code} for `{person}`"),
			)),
		}
	}

	/// By `ISteamUser/GetPlayerSummaries`, in no order.
	async fn profiles(&self, ids: &[SmolStr]) -> Result<Vec<SteamProfile>> {
		let mut profiles = Vec::with_capacity(ids.len());
		for ids in ids.chunks(Self::MOST_PEOPLE) {
			let request = Request::get("ISteamUser/GetPlayerSummaries/v2/")
				.with_param("steamids", &ids.join(","));
			let players = self
				.get::<WireAnswer<WirePlayers>>("read profiles", request)
				.await?
				.response
				.players;
			profiles.extend(players.into_iter().map(WirePlayer::read));
		}
		profiles.xok()
	}

	async fn profile_of(&self, id: SmolStr) -> Result<SteamProfile> {
		self.profiles(core::slice::from_ref(&id))
			.await?
			.into_iter()
			.next()
			.ok_or_else(|| {
				self.error(
					"read profiles",
					ApiFailureKind::NotFound,
					format!("nobody on Steam has the id {id}"),
				)
			})
	}

	/// The profile of `person`, or of the account's own for `None`.
	pub async fn profile(&self, person: Option<&str>) -> Result<SteamProfile> {
		self.profile_of(self.person(person).await?).await
	}

	/// The friends of `person`, by name.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Forbidden`] where their list is hidden.
	/// An answer of nothing is a list of none, but of a hidden profile.
	pub async fn friends(
		&self,
		person: Option<&str>,
	) -> Result<Vec<SteamFriend>> {
		let action = "list friends";
		let id = self.person(person).await?;
		let hidden = || {
			let message = format!("the friends of {id} are hidden");
			self.error(action, ApiFailureKind::Forbidden, message)
		};
		// 1. the list, a private one being a 401 as a refused key is
		let request = Request::get("ISteamUser/GetFriendList/v1/")
			.with_param("steamid", &id)
			.with_param("relationship", "friend");
		let answer = match self.get::<WireFriendsAnswer>(action, request).await
		{
			Ok(answer) => answer,
			Err(err) if Self::is_unauthorized(&err) => {
				// a good key reads whose list it is
				self.profile_of(id.clone()).await?;
				return Err(hidden());
			}
			Err(err) => return Err(err),
		};
		let friends = match answer.friendslist {
			Some(list) => list.friends,
			// published clients say a list of none may be answered so, and a
			// private one has the 401 above
			None if self.profile_of(id.clone()).await?.is_visible => default(),
			None => return Err(hidden()),
		};
		// 2. who they are
		let ids = friends
			.iter()
			.map(|friend| friend.steamid.clone())
			.collect::<Vec<_>>();
		let mut profiles = self
			.profiles(&ids)
			.await?
			.into_iter()
			.map(|profile| (profile.id.clone(), profile))
			.collect::<HashMap<_, _>>();
		let mut friends = friends
			.into_iter()
			.map(|friend| friend.read(&mut profiles))
			.collect::<Vec<_>>();
		friends.sort_by_cached_key(|friend| {
			let name =
				friend.profile.as_ref().map(|who| who.name.to_lowercase());
			(name.is_none(), name, friend.id.clone())
		});
		friends.xok()
	}

	fn is_unauthorized(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == ApiFailureKind::Unauthorized)
	}

	// ---- play ----

	/// Every game `person` has, the free ones they played among them, the most
	/// played first.
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Forbidden`] where their games are hidden.
	pub async fn games(&self, person: Option<&str>) -> Result<SteamLibrary> {
		let mut library = self
			.library(
				"list games",
				"IPlayerService/GetOwnedGames/v1/",
				person,
				// neither the names nor the free games come unasked
				json!({
					"include_appinfo": true,
					"include_played_free_games": true,
				}),
			)
			.await?;
		library
			.games
			.sort_by_key(|game| (core::cmp::Reverse(game.minutes), game.id));
		library.xok()
	}

	/// What `person` played in the last two weeks, the most played first.
	///
	/// # Errors
	/// As [`games`](Self::games) does.
	pub async fn recent(&self, person: Option<&str>) -> Result<SteamLibrary> {
		let mut library = self
			.library(
				"list recent games",
				"IPlayerService/GetRecentlyPlayedGames/v1/",
				person,
				json!({}),
			)
			.await?;
		library.games.sort_by_key(|game| {
			(core::cmp::Reverse(game.recent_minutes), game.id)
		});
		library.xok()
	}

	async fn library(
		&self,
		action: &str,
		path: &str,
		person: Option<&str>,
		mut input: serde_json::Value,
	) -> Result<SteamLibrary> {
		let id = self.person(person).await?;
		// a number, as the example of
		// [service interfaces](https://partner.steamgames.com/doc/webapi_overview)
		// has it
		input["steamid"] = json!(id.parse::<u64>()?);
		let answer = self.get_service::<WireGames>(action, path, input).await?;
		// nothing at all is not a library of none
		if answer.game_count.is_none() && answer.games.is_none() {
			return Err(self.error(
				action,
				ApiFailureKind::Forbidden,
				format!("the games of {id} are hidden"),
			));
		}
		let games = answer
			.games
			.unwrap_or_default()
			.into_iter()
			.map(WireGame::read)
			.collect::<Vec<_>>();
		SteamLibrary {
			total: answer.game_count.unwrap_or(games.len() as u32),
			games,
		}
		.xok()
	}

	/// How far `person` is in `game`, in the words of `language`.
	///
	/// # Errors
	/// Errors where Steam answers that it has none to give, ie hidden ones, in
	/// its own words.
	pub async fn achievements(
		&self,
		game: u32,
		person: Option<&str>,
		language: &str,
	) -> Result<SteamAchievements> {
		let action = "list achievements";
		let id = self.person(person).await?;
		let request = Request::get("ISteamUserStats/GetPlayerAchievements/v1/")
			.with_param("steamid", &id)
			.with_param("appid", &game.to_string())
			.with_param("l", language);
		let answer = self
			.get::<WireAchievementsAnswer>(action, request)
			.await?
			.playerstats;
		match answer.reason() {
			Some(reason) => {
				Err(self.error(action, ApiFailureKind::Unknown, reason))
			}
			None => answer.read(game).xok(),
		}
	}

	// ---- news ----

	/// What was posted about `game`, the latest first, from where `page` says.
	///
	/// `length` is the most of each text, a longer one being cut down to a
	/// blurb, and `None` has them whole.
	pub async fn news(
		&self,
		game: u32,
		length: Option<u32>,
		page: Option<&PageCursor>,
	) -> Result<Paged<SteamPost>> {
		let page = page.map(SteamNewsPage::parse).transpose()?;
		let asked = match &page {
			None => SteamNewsPage::SIZE,
			// those it had come again
			Some(page) => SteamNewsPage::SIZE + page.had.len(),
		};
		let mut request = Request::get("ISteamNews/GetNewsForApp/v2/")
			.with_param("appid", &game.to_string())
			// 0 is the whole of it, as a length of none is not
			.with_param("maxlength", &length.unwrap_or(0).to_string())
			.with_param("count", &asked.to_string());
		if let Some(page) = &page {
			request = request.with_param("enddate", &page.before.to_string());
		}
		let news = self
			.get::<WireNewsAnswer>("list news", request)
			.await?
			.appnews;
		let is_all = news.count.is_some_and(|all| news.newsitems.len() >= all);
		let had = page.as_ref().map(|page| page.had.as_slice());
		let mut posts = news
			.newsitems
			.into_iter()
			.map(WirePost::read)
			.filter(|post| !had.is_some_and(|had| had.contains(&post.id)))
			.collect::<Vec<_>>();
		posts.sort_by_key(|post| core::cmp::Reverse(post.posted));
		Paged {
			next: match is_all {
				true => None,
				false => SteamNewsPage::after(&posts, page.as_ref()),
			},
			items: posts,
		}
		.xok()
	}
}

/// Where a listing of news goes on: before a second past its last post, since
/// several may share one, but for those it had by then.
#[derive(Debug, PartialEq)]
struct SteamNewsPage {
	/// Unix seconds.
	before: i64,
	had: Vec<SmolStr>,
}

impl SteamNewsPage {
	/// As many as are
	/// [answered unasked](https://partner.steamgames.com/doc/webapi/ISteamNews).
	const SIZE: usize = 20;

	/// Where to go on after `posts`, which came of `page`. `None` where there
	/// were none.
	fn after(posts: &[SteamPost], page: Option<&Self>) -> Option<PageCursor> {
		let before = posts.last()?.posted.secs() + 1;
		// "earlier than", though one as late is left out too if it comes
		let late = posts
			.iter()
			.filter(|post| post.posted.secs() <= before)
			.map(|post| post.id.clone());
		let had = page
			.filter(|page| page.before <= before + 1)
			.map(|page| page.had.clone())
			.unwrap_or_default();
		let had = had.into_iter().chain(late).collect::<Vec<_>>().join(",");
		PageCursor::new(format!("{before}:{had}")).xsome()
	}

	fn parse(cursor: &PageCursor) -> Result<Self> {
		let parsed =
			cursor.as_str().split_once(':').and_then(|(before, had)| {
				Self {
					before: before.parse().ok()?,
					had: had.split(',').map(SmolStr::from).collect(),
				}
				.xsome()
			});
		parsed.ok_or_else(|| {
			bevyhow!("`{}` is no page of the news", cursor.as_str())
		})
	}
}
