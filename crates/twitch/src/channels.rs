//! Channels: what is on, who follows whom, and what one's own says of itself.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// What a channel says of itself and whether it is live, `null` where there is
/// none.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchGetChannel(
	/// What its address ends with, ie `beetmania`, the account's own by
	/// default.
	#[param]
	channel: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let channel = channel.as_deref().map(TwitchLogin::parse).transpose()?;
	let channel = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.channel(channel.as_ref())
		.await?;
	MediaBytes::serialize(MediaType::Json, &channel)
}

/// The channels the user follows that are live now.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchLive(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let live = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.live(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &live)
}

/// Streams that are on now, the most watched first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchStreams(
	/// Only of this channel, one for each of a hundred at the most.
	#[param]
	channel: Vec<SmolStr>,
	/// Only of this category, by its whole name.
	#[param]
	category: Option<SmolStr>,
	/// Only in this language, ie `en`.
	#[param]
	language: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let filter = TwitchStreamFilter {
		channels: channel
			.iter()
			.map(|channel| TwitchLogin::parse(channel))
			.collect::<Result<_>>()?,
		category,
		language,
	};
	let streams = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.streams(&filter, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &streams)
}

/// The channels the user follows, the last followed first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchFollowing(
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let following = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.following(page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &following)
}

/// Who follows a channel, the last to first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchFollowers(
	/// One the user moderates, their own by default.
	#[param]
	channel: Option<SmolStr>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let channel = channel.as_deref().map(TwitchLogin::parse).transpose()?;
	let followers = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.followers(channel.as_ref(), page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &followers)
}

/// Channels whose name begins with the words, or those live whose name or
/// category does.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchSearch(
	#[param] query: String,
	/// Only those that are live now.
	#[param]
	live: bool,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let found = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.search(&query, live, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// Games and other categories by the words their name holds.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchCategories(
	#[param] query: String,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let found = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.categories(&query, page.map(PageCursor::new))
		.await?;
	MediaBytes::serialize(MediaType::Json, &found)
}

/// Change what the user's own channel says of itself, live or not. What is left
/// out stays as it is.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn TwitchUpdateChannel(
	#[param] title: Option<String>,
	/// The category, by its whole name, or empty for none.
	#[param]
	category: Option<SmolStr>,
	/// Two letters, ie `en`, or `other`.
	#[param]
	language: Option<SmolStr>,
	/// A tag to have, ten at the most, in place of every one there is.
	#[param]
	tag: Vec<SmolStr>,
	/// Have no tags.
	#[param]
	untag: bool,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let update = TwitchChannelUpdate {
		title,
		category,
		language,
		tags: match (untag, tag.is_empty()) {
			(true, false) => bevybail!("give tags or `untag`, not both"),
			(false, true) => None,
			_ => Some(tag),
		},
	};
	let channel = ProductMount::own_of::<TwitchClient>(&cx.caller)
		.await?
		.update_channel(update)
		.await?;
	MediaBytes::serialize(MediaType::Json, &channel)
}

/// A channel and what it says of itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwitchChannel {
	pub channel: TwitchUser,
	/// What the user says of themselves.
	pub about: String,
	/// Of the stream that is on, else of the last there was.
	pub title: String,
	pub category: Option<TwitchCategory>,
	pub tags: Vec<SmolStr>,
	/// Two letters, or `other`.
	pub language: SmolStr,
	/// The one that is on now.
	pub stream: Option<TwitchStream>,
}

/// A channel a search found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwitchFound {
	pub channel: TwitchUser,
	pub title: String,
	pub category: Option<TwitchCategory>,
	pub is_live: bool,
	/// When its stream started, for one that is live.
	#[serde(default, with = "beet::prelude::timestamp_iso8601::option")]
	pub started: Option<Timestamp>,
}

/// One user following another's channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TwitchFollow {
	/// Whoever the listing is of: those followed, or those who follow.
	pub user: TwitchUser,
	#[serde(with = "beet::prelude::timestamp_iso8601")]
	pub followed: Timestamp,
}

/// Which streams to list, every one where nothing is said.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TwitchStreamFilter {
	/// A hundred at the most.
	pub channels: Vec<TwitchLogin>,
	pub category: Option<SmolStr>,
	pub language: Option<SmolStr>,
}

/// What to change of a channel, `None` staying as it is.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TwitchChannelUpdate {
	pub title: Option<String>,
	/// Empty for none.
	pub category: Option<SmolStr>,
	pub language: Option<SmolStr>,
	pub tags: Option<Vec<SmolStr>>,
}

impl TwitchChannelUpdate {
	/// By [Modify Channel Information](https://dev.twitch.tv/docs/api/reference/channels#modify-channel-information).
	const TAGS: usize = 10;
	const LONGEST_TAG: usize = 25;

	/// # Errors
	/// Errors where it changes nothing, or what Twitch would refuse.
	fn check(&self) -> Result {
		if self == &Self::default() {
			bevybail!("say what to change of the channel");
		}
		if let Some(title) = &self.title {
			TwitchClient::check_title(title)?;
		}
		let tags = self.tags.as_deref().unwrap_or_default();
		if tags.len() > Self::TAGS {
			bevybail!(
				"a channel has {} tags at the most, and not {}",
				Self::TAGS,
				tags.len()
			);
		}
		for tag in tags {
			let is_tag = !tag.is_empty()
				&& tag.chars().count() <= Self::LONGEST_TAG
				&& tag.chars().all(char::is_alphanumeric);
			if !is_tag {
				bevybail!(
					"`{tag}` is no tag: one is up to {} letters and numbers, \
					 with no spaces",
					Self::LONGEST_TAG
				);
			}
		}
		OK
	}
}

/// The lines shown to whoever is asked to consent.
impl TwitchClient {
	/// What a call would have the channel say.
	pub(crate) async fn describe_update_channel(
		cx: ActionContext<Request>,
	) -> Result<String> {
		let client = ProductMount::own_of::<Self>(&cx.caller).await?;
		let mut changes = Vec::new();
		for (name, said) in [("title", "titled"), ("language", "in")] {
			if let Some(value) = Verb::find_argument(&cx.input, name)? {
				changes.push(format!("{said} `{value}`"));
			}
		}
		match Verb::find_argument(&cx.input, "category")?.as_deref() {
			Some("") => changes.push("of no category".into()),
			Some(category) => changes.push(format!("of `{category}`")),
			None => {}
		}
		let has = |name: &str| cx.input.params().last(name).is_some();
		if has("tag") || has("untag") {
			changes.push("with other tags".into());
		}
		format!(
			"the channel `{}`, which would be {}",
			client.me().await?.login,
			changes.join(", ")
		)
		.xok()
	}
}

impl TwitchClient {
	/// The longest title of a channel, and of a stream to come.
	const LONGEST_TITLE: usize = 140;

	pub(crate) fn check_title(title: &str) -> Result {
		let length = title.chars().count();
		if title.trim().is_empty() || length > Self::LONGEST_TITLE {
			bevybail!(
				"a title is of 1 to {} characters, and not {length}",
				Self::LONGEST_TITLE
			);
		}
		OK
	}

	/// `None` where nobody is called that
	/// ([Get Channel Information](https://dev.twitch.tv/docs/api/reference/channels#get-channel-information)).
	pub async fn channel(
		&self,
		channel: Option<&TwitchLogin>,
	) -> Result<Option<TwitchChannel>> {
		// 1. whose it is
		let login = match channel {
			Some(channel) => channel.clone(),
			None => TwitchLogin::parse(&self.me().await?.login)?,
		};
		let Some(user) = self.find_user(&login).await? else {
			return None.xok();
		};
		let channel = user.user();
		// 2. what it says
		let request =
			Request::get("channels").with_param("broadcaster_id", &channel.id);
		let Some(said) = self
			.read::<WireChannel>("get channel", request)
			.await?
			.data
			.into_iter()
			.next()
		else {
			return None.xok();
		};
		// 3. what is on
		let request =
			Request::get("streams").with_param("user_id", &channel.id);
		let stream = self
			.read::<WireStream>("list streams", request)
			.await?
			.data
			.into_iter()
			.next()
			.map(TwitchStream::from);
		TwitchChannel {
			channel,
			about: user.description,
			category: said.category(),
			title: said.title,
			tags: said.tags,
			language: said.broadcaster_language,
			stream,
		}
		.xsome()
		.xok()
	}

	/// A page of the channels followed that are live, of the first two thousand
	/// followed
	/// ([Get Followed Streams](https://dev.twitch.tv/docs/api/reference/streams#get-followed-streams)).
	pub async fn live(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchStream>> {
		let request = Request::get("streams/followed")
			.with_param("user_id", &self.me().await?.id);
		self.page::<WireStream>("list live channels", request, page.as_ref())
			.await?
			.map(TwitchStream::from)
			.xok()
	}

	/// ([Get Streams](https://dev.twitch.tv/docs/api/reference/streams#get-streams))
	pub async fn streams(
		&self,
		filter: &TwitchStreamFilter,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchStream>> {
		if filter.channels.len() > 100 {
			bevybail!("Twitch is asked of 100 channels at once at the most");
		}
		let mut request = Request::get("streams").with_param("type", "live");
		for channel in &filter.channels {
			request = request.with_param("user_login", channel.as_str());
		}
		if let Some(category) = &filter.category {
			let category = self.category(category).await?;
			request = request.with_param("game_id", &category.id);
		}
		if let Some(language) = &filter.language {
			request = request.with_param("language", language);
		}
		self.page::<WireStream>("list streams", request, page.as_ref())
			.await?
			.map(TwitchStream::from)
			.xok()
	}

	/// ([Get Followed Channels](https://dev.twitch.tv/docs/api/reference/channels#get-followed-channels))
	pub async fn following(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchFollow>> {
		let request = Request::get("channels/followed")
			.with_param("user_id", &self.me().await?.id);
		self.page("list followed channels", request, page.as_ref())
			.await?
			.try_map(TwitchFollow::read)
	}

	/// ([Get Channel Followers](https://dev.twitch.tv/docs/api/reference/channels#get-channel-followers))
	///
	/// # Errors
	/// Errors with [`ApiFailureKind::Forbidden`] for a channel the user does not
	/// moderate, of whose followers Twitch tells the count alone.
	pub async fn followers(
		&self,
		channel: Option<&TwitchLogin>,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchFollow>> {
		const ACTION: &str = "list followers";
		let request = Request::get("channels/followers")
			.with_param("broadcaster_id", &self.channel_id(channel).await?);
		let is_first = page.is_none();
		let request = Self::paged(request, Self::PAGE, page.as_ref());
		let found = self.read::<WirePerson>(ACTION, request).await?;
		let is_counted = found.total.is_some_and(|total| total > 0);
		let found = found.paged();
		if is_first
			&& is_counted
			&& found.items.is_empty()
			&& found.next.is_none()
		{
			return Err(self.error(
				ACTION,
				ApiFailureKind::Forbidden,
				"Twitch tells who follows a channel to its owner and its \
				 moderators alone",
			));
		}
		found.try_map(TwitchFollow::read)
	}

	/// ([Search Channels](https://dev.twitch.tv/docs/api/reference/search#search-channels))
	pub async fn search(
		&self,
		query: &str,
		is_live: bool,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchFound>> {
		let request = Request::get("search/channels")
			.with_param("query", Self::words(query)?)
			.with_param("live_only", &is_live.to_string());
		self.page::<WireFound>("search channels", request, page.as_ref())
			.await?
			.map(|found| TwitchFound {
				category: found.category(),
				channel: TwitchUser {
					id: found.id,
					login: found.broadcaster_login,
					name: found.display_name,
				},
				title: found.title,
				is_live: found.is_live,
				started: found.started_at,
			})
			.xok()
	}

	/// ([Search Categories](https://dev.twitch.tv/docs/api/reference/search#search-categories))
	pub async fn categories(
		&self,
		query: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<TwitchCategory>> {
		let request = Request::get("search/categories")
			.with_param("query", Self::words(query)?);
		self.page("search categories", request, page.as_ref()).await
	}

	fn words(query: &str) -> Result<&str> {
		match query.trim() {
			"" => bevybail!("say what to look for"),
			query => query.xok(),
		}
	}

	/// Change the user's own channel, answering it as it then is
	/// ([Modify Channel Information](https://dev.twitch.tv/docs/api/reference/channels#modify-channel-information)).
	///
	/// # Errors
	/// Errors where nothing is changed, or before anything is where Twitch would
	/// refuse it.
	pub async fn update_channel(
		&self,
		update: TwitchChannelUpdate,
	) -> Result<TwitchChannel> {
		const ACTION: &str = "update channel";
		// 1. what to change
		update.check()?;
		let mut body = json!({});
		if let Some(title) = update.title {
			body["title"] = title.into();
		}
		if let Some(category) = &update.category {
			body["game_id"] = match category.as_str() {
				"" => "".into(),
				name => self.category(name).await?.id.as_str().into(),
			};
		}
		if let Some(language) = &update.language {
			body["broadcaster_language"] = language.as_str().into();
		}
		if let Some(tags) = &update.tags {
			body["tags"] = json!(tags);
		}
		// 2. the change, which lands on the same however often it is made
		let request = Request::patch("channels")
			.with_param("broadcaster_id", &self.me().await?.id)
			.with_json_body(&body)?;
		self.request(ACTION, request, Self::repeatable()).await?;
		// 3. what came of it, which Twitch does not answer
		let why = match self.channel(None).await {
			Ok(Some(channel)) => return channel.xok(),
			Ok(None) => "it is not there".to_string(),
			Err(err) => err.to_string(),
		};
		Err(self.error(
			ACTION,
			ApiFailureKind::OutcomeUnknown,
			format!("it was accepted, and the channel cannot be read: {why}"),
		))
	}
}

impl TwitchFollow {
	fn read(person: WirePerson) -> Result<Self> {
		Self {
			followed: person
				.followed_at
				.ok_or_else(|| bevyhow!("Twitch says no time of a follow"))?,
			user: person.into(),
		}
		.xok()
	}
}
