//! [`SlackLink`], what the parts of a [`Slack`] tag share.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// One app's client, and what this run has learned of its workspace, shared by
/// the handle, the feed and the socket of its tag.
#[derive(Clone)]
pub(crate) struct SlackLink {
	client: SlackClient,
	account: SmolStr,
	known: Arc<Mutex<Known>>,
}

#[derive(Default)]
struct Known {
	me: Option<SlackIdentity>,
	people: HashMap<SmolStr, SlackPerson>,
	channels: HashMap<SmolStr, SlackChannel>,
	/// Who said the message a thread is beneath, by its channel and time.
	parents: HashMap<(SmolStr, SmolStr), Option<SmolStr>>,
}

impl SlackLink {
	pub fn new(client: SlackClient, account: impl Into<SmolStr>) -> Self {
		Self {
			client,
			account: account.into(),
			known: default(),
		}
	}

	pub fn client(&self) -> &SlackClient { &self.client }
	pub fn account(&self) -> &SmolStr { &self.account }

	fn known(&self) -> MutexGuard<'_, Known> {
		self.known.lock().unwrap_or_else(PoisonError::into_inner)
	}

	// ---- who and where ----

	/// The bot, asked for once a run.
	pub async fn me(&self) -> Result<SlackIdentity> {
		if let Some(me) = self.known().me.clone() {
			return me.xok();
		}
		let me = self.client.identity().await?;
		self.known().me = Some(me.clone());
		me.xok()
	}

	/// Somebody, asked for once a run. One nobody may know of goes by their id.
	pub async fn person(&self, user: &str) -> Result<SlackPerson> {
		#[derive(Deserialize)]
		struct Answer {
			user: SlackUser,
		}
		if let Some(person) = self.known().people.get(user) {
			return person.clone().xok();
		}
		let person = match self
			.client
			.read::<Answer>("users.info", &[("user", user)])
			.await
		{
			Ok(answer) => answer.user.into(),
			Err(err) if Self::is_closed(&err) => SlackPerson {
				name: user.into(),
				is_bot: false,
			},
			Err(err) => return Err(err),
		};
		self.known().people.insert(user.into(), person.clone());
		person.xok()
	}

	pub async fn actor(&self, user: &str) -> Result<ThreadActor> {
		let person = self.person(user).await?;
		Self::named(user, &person)
	}

	fn named(id: &str, person: &SlackPerson) -> Result<ThreadActor> {
		ThreadActor::new_with_id(
			SlackIds::actor(id)?,
			person.name.as_str(),
			match person.is_bot {
				true => ThreadActorKind::Agent,
				false => ThreadActorKind::User,
			},
		)
		.xok()
	}

	pub fn remember(&self, channels: impl IntoIterator<Item = SlackChannel>) {
		let mut known = self.known();
		for channel in channels {
			known.channels.insert(channel.id.clone(), channel);
		}
	}

	/// The channel an event names, asked for where nothing has told of it. One
	/// Slack will not tell of, ie where the app was mentioned and is not, is
	/// what the event says.
	pub async fn channel(
		&self,
		id: &str,
		kind: Option<&str>,
	) -> Result<SlackChannel> {
		#[derive(Deserialize)]
		struct Answer {
			channel: SlackChannel,
		}
		if let Some(channel) = self.known().channels.get(id) {
			return channel.clone().xok();
		}
		let channel = match self
			.client
			.read::<Answer>("conversations.info", &[("channel", id)])
			.await
		{
			Ok(answer) => answer.channel,
			Err(err) if Self::is_closed(&err) => {
				return SlackChannel::told(id, kind).xok();
			}
			Err(err) => return Err(err),
		};
		self.remember([channel.clone()]);
		channel.xok()
	}

	/// `channel`, or the thread beneath a message of it, a direct one going by
	/// the other person's name.
	pub async fn thread(
		&self,
		channel: &SlackChannel,
		beneath: Option<&str>,
	) -> Result<VendorThread> {
		if let Some(beneath) = beneath {
			return VendorThread {
				id: SlackIds::thread(&channel.id, Some(beneath))?,
				name: None,
				kind: VendorThreadKind::Subthread {
					parent: SlackIds::thread(&channel.id, None)?,
					beneath: Some(SlackIds::post(beneath)?),
				},
			}
			.xok();
		}
		VendorThread {
			id: SlackIds::thread(&channel.id, None)?,
			name: match (&channel.name, &channel.user) {
				(Some(name), _) if !name.is_empty() => Some(name.clone()),
				(_, Some(user)) => Some(self.person(user).await?.name),
				_ => None,
			},
			kind: channel.kind(),
		}
		.xok()
	}

	/// Whose message `message` answers beneath, asked for once a run where it
	/// does not say, as no page promises an event does.
	async fn answered(
		&self,
		channel: &str,
		message: &SlackMessage,
	) -> Result<Option<SmolStr>> {
		let Some(parent) = message.beneath() else {
			return None.xok();
		};
		if message.parent_user_id.is_some() {
			return message.parent_user_id.clone().xok();
		}
		let key = (SmolStr::from(channel), SmolStr::from(parent));
		if let Some(user) = self.known().parents.get(&key) {
			return user.clone().xok();
		}
		// the first of them is the one they are beneath
		let user = self
			.page("conversations.replies", &[
				("channel", channel),
				("ts", parent),
				("limit", "1"),
			])
			.await?
			.items
			.into_iter()
			.find(|held| held.ts == parent)
			.and_then(|held| held.user);
		self.known().parents.insert(key, user.clone());
		user.xok()
	}

	/// Whether `err` is of something Slack will not show the app, or that is
	/// gone, rather than of the app or the moment.
	pub fn is_closed(err: &BevyError) -> bool {
		err.downcast_ref::<ApiError>().is_some_and(|err| {
			matches!(
				err.failure.kind,
				ApiFailureKind::Forbidden | ApiFailureKind::NotFound
			)
		})
	}

	// ---- what is said ----

	/// `message` of `channel` as the change it lands as, `None` for one no
	/// person said, `event` being what happened to it.
	///
	/// A message is named by its channel and its time, which its event and the
	/// history both say, and an edit by the time of that too.
	pub async fn change(
		&self,
		channel: &SlackChannel,
		message: &SlackMessage,
		event: fn(VendorPost) -> PostEvent,
	) -> Result<Option<Change>> {
		let me = self.me().await?;
		// 1. another bot is never answered, nor is itself
		let Some(user) = message.user.as_deref().filter(|user| {
			!message.is_by_bot() && message.is_said() && *user != me.user_id
		}) else {
			return None.xok();
		};
		if self.person(user).await?.is_bot {
			return None.xok();
		}
		// 2. where it was said, and whether that is to the account
		let addressed = channel.is_im
			// a channel named after it is its own
			|| channel.name.as_ref() == Some(&me.user)
			|| SlackMarkup::users(message.words()).contains(&me.user_id)
			|| self.answered(&channel.id, message).await?.as_ref()
				== Some(&me.user_id);
		let arrival = PostArrival {
			product: Slack::ID.into(),
			account: self.account.clone(),
			thread: self.thread(channel, message.beneath()).await?,
			event: event(self.post(&channel.id, message).await?),
			addressed,
		};
		let id = match (&arrival.event, &message.edited) {
			(PostEvent::Edited(_), Some(edited)) => {
				format!("{}:{}@{}", channel.id, message.ts, edited.ts)
			}
			_ => format!("{}:{}", channel.id, message.ts),
		};
		arrival.into_change(id.into()).xsome().xok()
	}

	/// The change that the message `ts` of `channel` is gone, `was` being it
	/// where Slack says.
	pub async fn deletion(
		&self,
		channel: &SlackChannel,
		ts: &str,
		was: Option<&SlackMessage>,
	) -> Result<Change> {
		PostArrival {
			product: Slack::ID.into(),
			account: self.account.clone(),
			thread: self
				.thread(channel, was.and_then(SlackMessage::beneath))
				.await?,
			event: PostEvent::Deleted {
				author: was
					.and_then(|was| was.user.as_deref())
					.map(SlackIds::actor)
					.transpose()?,
				post: SlackIds::post(ts)?,
			},
			addressed: false,
		}
		.into_change(format!("{}:{ts}@deleted", channel.id).into())
		.xok()
	}

	/// `message` as it was said, the mention of the account left out.
	pub async fn post(
		&self,
		channel: &str,
		message: &SlackMessage,
	) -> Result<VendorPost> {
		let me = self.me().await?;
		// 1. by whom, an app that is no user going by the name it gave
		let author = match (&message.user, &message.bot_id) {
			(Some(user), _) => self.actor(user).await?,
			(None, Some(bot)) => Self::named(bot, &SlackPerson {
				name: message.username.clone().unwrap_or_else(|| bot.clone()),
				is_bot: true,
			})?,
			(None, None) => bevybail!("Slack named nobody as its author"),
		};
		// 2. the people it names
		let mut names = HashMap::<SmolStr, SmolStr>::default();
		for user in SlackMarkup::users(message.words()) {
			if user != me.user_id {
				let person = self.person(&user).await?;
				names.insert(user, person.name);
			}
		}
		let text = SlackMarkup::read(message.words(), &SlackNames {
			me: &me.user_id,
			user: &|id| names.get(id).cloned(),
			channel: &|id| {
				self.known()
					.channels
					.get(id)
					.and_then(|channel| channel.name.clone())
			},
		})?;
		let has_thread =
			message.thread_ts.as_deref() == Some(message.ts.as_str());
		VendorPost {
			id: SlackIds::post(&message.ts)?,
			author,
			text,
			files: message.files().iter().map(SlackFile::vendor_file).collect(),
			sent: message.time().timestamp(),
			reply_to: None,
			thread: has_thread
				.then(|| SlackIds::thread(channel, Some(&message.ts)))
				.transpose()?,
		}
		.xok()
	}

	// ---- its pages ----

	/// The channels it is in, however many are on one page.
	pub async fn channels(
		&self,
		page: Option<PageCursor>,
	) -> Result<Paged<SlackChannel>> {
		let mut params = vec![
			("types", "public_channel,private_channel,mpim,im"),
			("exclude_archived", "true"),
			("limit", "200"),
		];
		if let Some(page) = &page {
			params.push(("cursor", page.as_str()));
		}
		let answer = self
			.client
			.read::<SlackChannels>("users.conversations", &params)
			.await?;
		self.remember(answer.channels.iter().cloned());
		Paged {
			items: answer.channels,
			next: answer.response_metadata.and_then(SlackPaging::next),
		}
		.xok()
	}

	/// What was said in `channel`, newest first as Slack tells it.
	pub async fn messages(
		&self,
		channel: &str,
		page: Option<PageCursor>,
	) -> Result<Paged<SlackMessage>> {
		let mut params = vec![("channel", channel), ("limit", "100")];
		if let Some(page) = &page {
			params.push(("cursor", page.as_str()));
		}
		self.page("conversations.history", &params).await
	}

	/// The thread beneath `parent`, oldest first as Slack tells it, whole and
	/// `parent` first, or what is `after` a time without it.
	pub async fn replies(
		&self,
		channel: &str,
		parent: &str,
		after: Option<SlackTime>,
	) -> Result<Vec<SlackMessage>> {
		let after = after.map(|after| after.to_string());
		let mut messages = BTreeMap::new();
		let mut page = None::<PageCursor>;
		loop {
			let mut params =
				vec![("channel", channel), ("ts", parent), ("limit", "200")];
			if let Some(after) = &after {
				params.push(("oldest", after));
			}
			if let Some(page) = &page {
				params.push(("cursor", page.as_str()));
			}
			let held = self.page("conversations.replies", &params).await?;
			// the parent may lead every page, so each is kept once
			messages.extend(
				held.items
					.into_iter()
					.filter(|message| after.is_none() || message.ts != parent)
					.map(|message| (message.time(), message)),
			);
			page = held.next;
			if page.is_none() {
				return messages.into_values().collect::<Vec<_>>().xok();
			}
		}
	}

	async fn page(
		&self,
		method: &str,
		params: &[(&str, &str)],
	) -> Result<Paged<SlackMessage>> {
		let answer = self.client.read::<SlackMessages>(method, params).await?;
		Paged {
			items: answer.messages,
			next: answer.response_metadata.and_then(SlackPaging::next),
		}
		.xok()
	}
}
