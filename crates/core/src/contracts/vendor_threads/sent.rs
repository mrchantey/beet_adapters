//! What goes back: which of a thread's posts are sent to the vendor, and the
//! rows remembering that they were.
use super::window::VendorThreadLocks;
use crate::prelude::*;
use beet::prelude::*;

/// A post sent to the vendor, a row of the package's tables for each id it
/// went under, found by the post or by that id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub struct SentPost {
	pub address: VendorThreadAddress,
	pub sent_as: VendorPostId,
	/// The path of the post's document.
	pub post: DocPath,
	/// Which of the ids the post went under this is.
	pub part: u32,
}

impl TableStoreRow for SentPost {
	fn table_name() -> SmolStr { "vendor_thread_sent".into() }
	fn key(&self) -> TableKey { self.address.origin(&self.sent_as).into() }
	fn indexes() -> Vec<TableIndex> {
		vec![TableIndex::new("by_post", ["post"])]
	}
}

impl SentPost {
	/// What a row names `post` of the thread `window` shows by.
	pub(super) async fn path_of(
		window: &AsyncEntity,
		post: PostId,
	) -> Result<DocPath> {
		window
			.get::<Thread, _>(move |thread| thread.post_path(post))
			.await?
	}

	/// Remember that `post` went under each of `sent`.
	pub(super) async fn record(
		entity: &AsyncEntity,
		address: &VendorThreadAddress,
		post: DocPath,
		sent: &[VendorPostId],
	) -> Result {
		let tables = VendorThreadLink::tables(entity).await?;
		for (part, sent_as) in sent.iter().enumerate() {
			tables
				.table::<Self>()
				.put(Self {
					address: address.clone(),
					sent_as: sent_as.clone(),
					post: post.clone(),
					part: part as u32,
				})
				.await?;
		}
		OK
	}
}

/// Which thread here a vendor's thread is, a row kept as long as ours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TypePath)]
pub struct VendorThreadLink {
	pub address: VendorThreadAddress,
	pub thread: ThreadId,
	/// The newest post sent or passed over.
	pub sent: Option<PostId>,
	/// Whether its window was open when last written.
	pub open: bool,
}

impl TableStoreRow for VendorThreadLink {
	fn table_name() -> SmolStr { "vendor_thread_link".into() }
	fn key(&self) -> TableKey { self.address.to_string().into() }
	fn indexes() -> Vec<TableIndex> {
		vec![TableIndex::new("by_thread", ["thread"])]
	}
}

impl VendorThreadLink {
	/// The package's tables, holding those of this module.
	pub(super) async fn tables(entity: &AsyncEntity) -> Result<TableStore> {
		let tables = PackageTableStore::resolve(entity).await?;
		tables.table::<Self>().store_try_create().await?;
		tables.table::<SentPost>().store_try_create().await?;
		tables.xok()
	}
}

impl VendorThreadAddress {
	/// Show in `changes/failed` that `name` failed here, ie `unsent`, `id`
	/// being the post it is about. Never told to anybody in the thread.
	pub(super) async fn park(
		&self,
		world: &AsyncWorld,
		name: &'static str,
		id: impl Into<SmolStr>,
		error: impl core::fmt::Display,
	) {
		warn!("{name} in `{self}`: {error}");
		let change = Change::named("posts", name, self.thread.clone(), id);
		let parked = async {
			let tag = self.product_tag(world).await.ok_or_else(|| {
				bevyhow!("no `{}` is declared here", self.product)
			})?;
			ChangeFeed::park(&tag, change, error).await
		}
		.await;
		if let Err(err) = parked {
			warn!("that is not in `changes/failed`: {err}");
		}
	}
}

/// Signals a window's outbox that its thread changed.
#[derive(Component)]
pub(super) struct VendorWindowWake(Option<OnceValue<()>>);

/// Sends what is said in a window's thread, for as long as the window stays.
pub(super) struct VendorThreadOutbox {
	window: AsyncEntity,
	tables: TableStore,
	link: VendorThreadLink,
	idle: Duration,
	opened: Timestamp,
	/// When the account was last shown as typing.
	typed: Option<Timestamp>,
}

impl VendorThreadOutbox {
	/// How often a vendor is told the account is typing, the shortest any
	/// shows it for.
	const TYPING: Duration = Duration::from_secs(5);
	/// How long until what could not be stored or found is tried again.
	const RETRY: Duration = Duration::from_secs(30);
	/// Sent in place of what a failed model would have said.
	const NO_ANSWER: &'static str =
		"Sorry, no answer could be given just now. Please try again later.";

	pub fn new(
		window: AsyncEntity,
		tables: TableStore,
		link: VendorThreadLink,
		idle: Duration,
	) -> Self {
		Self {
			window,
			tables,
			link,
			idle,
			opened: Timestamp::now(),
			typed: None,
		}
	}

	/// Wake each window whose thread changed.
	pub fn wake(
		mut windows: Query<
			&mut VendorWindowWake,
			(With<VendorWindow>, Changed<ThreadRecords>),
		>,
	) {
		for mut window in &mut windows {
			if let Some(signal) = window.0.take() {
				signal.signal(());
			}
		}
	}

	/// Send each post as it completes, then leave `idle` after the newest.
	pub async fn run(mut self) -> Result {
		loop {
			// listening before it looks, so nothing said between is missed
			let (signal, changed) = OnceValue::oneshot();
			self.window.insert(VendorWindowWake(Some(signal))).await?;
			let turn = VendorThreadLocks::lock(
				self.window.world(),
				&self.link.address,
			)
			.await;
			let wait = match self.send_due().await {
				Ok(()) => match self.stays_for().await? {
					Some(wait) => wait,
					None => return self.leave().await,
				},
				Err(err) => {
					warn!("nothing is sent to `{}`: {err}", self.link.address);
					Self::RETRY
				}
			};
			drop(turn);
			// waiting on people is not work
			AsyncSpawner::idle(async {
				async_ext::select(
					core::pin::pin!(changed.wait()),
					core::pin::pin!(time_ext::sleep(wait)),
				)
				.await;
			})
			.await;
		}
	}

	/// Send everything after `sent`, in order, one that fails being passed
	/// over.
	async fn send_due(&mut self) -> Result {
		let product = self.product().await?;
		let answer = product
			.get_cloned::<PostArrivals>()
			.await
			.unwrap_or_default()
			.answer;
		let sent = self.link.sent;
		let due = self
			.window
			.get::<ThreadRecords, _>(move |records| {
				OutgoingPost::due(records, sent, answer)
			})
			.await?;
		// stored first, so a crash neither says a thing twice nor leaves it
		// said by nobody
		if due.iter().any(|(_, outgoing)| outgoing.is_some()) {
			self.flush().await?;
		}
		for (post, outgoing) in due {
			self.link.sent = Some(post);
			let Some(outgoing) = outgoing else {
				continue;
			};
			let (address, world) = (&self.link.address, self.window.world());
			if let OutgoingPost::Failed { error } = &outgoing {
				address
					.park(world, "unanswered", post.to_string(), error)
					.await;
			}
			let threads = VendorThreads::of(&product).await?;
			if let Err(err) = self.send(&threads, post, outgoing).await {
				address.park(world, "unsent", post.to_string(), err).await;
			}
			self.store_link().await?;
		}
		OK
	}

	async fn send(
		&self,
		threads: &VendorThreads,
		id: PostId,
		outgoing: OutgoingPost,
	) -> Result {
		let thread = self.link.address.thread.clone();
		let (post, content) = match outgoing {
			OutgoingPost::Say(post) => {
				let content = self.content(&post).await?;
				(Some(post), content)
			}
			OutgoingPost::Failed { .. } => (None, Self::NO_ANSWER.into()),
			OutgoingPost::Edit { post, text } => {
				if let Some(sent_as) = self.sent_as(threads, post).await? {
					let text = self.words(&text).await?;
					threads.edit(thread, sent_as, text).await?;
				}
				return OK;
			}
			OutgoingPost::Delete { post } => {
				if let Some(sent_as) = self.sent_as(threads, post).await? {
					threads.delete(thread, sent_as).await?;
				}
				return OK;
			}
		};
		let reply_to = match post.and_then(|post| post.subject()) {
			Some(subject) if threads.supports(VendorThreadAbility::ReplyTo) => {
				self.vendors_own(subject).await?
			}
			_ => None,
		};
		// the post's own id, so sending it again sends nothing
		let token = CallToken::new(id.to_string());
		let (sent, failed) = match threads
			.send_split(thread, vec![content], reply_to, token)
			.await
		{
			Ok(sent) => (sent, None),
			// what did go is remembered
			Err(err) => match err.downcast_ref::<VendorThreadError>() {
				Some(VendorThreadError::PartlySent { sent, .. }) => {
					(sent.clone(), Some(err))
				}
				_ => return Err(err),
			},
		};
		SentPost::record(
			&self.window,
			&self.link.address,
			SentPost::path_of(&self.window, id).await?,
			&sent,
		)
		.await?;
		match failed {
			Some(err) => Err(err),
			None => OK,
		}
	}

	/// What the vendor is sent for `post`.
	async fn content(&self, post: &LoadedPost) -> Result<IntoPost> {
		match post.as_agent_post() {
			Some(AgentPost::Link(view)) => IntoPost::Url {
				url: view.url().into(),
				media_type: view.media_type(),
				file_stem: view.file_stem().map(str::to_string),
			}
			.xok(),
			Some(AgentPost::Attachments(view)) => {
				let file = view.file().ok_or_else(|| {
					bevyhow!("the post {} holds no file", post.id())
				})?;
				let bytes = match post.file_bytes(file.index()) {
					Some(bytes) => bytes.clone(),
					None => {
						self.window
							.get_cloned::<ThreadStore>()
							.await?
							.read_file(&file)
							.await?
					}
				};
				IntoPost::Bytes {
					media_type: file.media_type(),
					bytes: bytes.to_vec(),
					file_stem: file.file_stem().map(str::to_string),
				}
				.xok()
			}
			_ => {
				let text = self.words(post.text().unwrap_or_default()).await?;
				IntoPost::Text(text).xok()
			}
		}
	}

	/// `text` with a mention of anybody the thread does not hold only words.
	async fn words(&self, text: &str) -> Result<String> {
		let text = text.to_string();
		self.window
			.get::<ThreadRecords, _>(move |records| {
				PostMarkup::keep_mentions(&text, |actor| {
					records.actor(actor).is_ok()
				})
			})
			.await
	}

	/// The vendor's id for `post`, where it can be revised: the product does
	/// so, and it went under exactly one.
	async fn sent_as(
		&self,
		threads: &VendorThreads,
		post: PostId,
	) -> Result<Option<VendorPostId>> {
		if !threads.supports(VendorThreadAbility::Revise) {
			return Ok(None);
		}
		let post = SentPost::path_of(&self.window, post).await?;
		let mut sent = self
			.tables
			.table::<SentPost>()
			.scan_index("by_post", IndexScan::default().eq([post.to_string()]))
			.await?
			.rows
			.into_iter()
			.filter(|sent| sent.address == self.link.address);
		match (sent.next(), sent.next()) {
			(Some(only), None) => Some(only.sent_as),
			_ => None,
		}
		.xok()
	}

	/// The vendor's id for `post`, whether it was said there or sent.
	async fn vendors_own(&self, post: PostId) -> Result<Option<VendorPostId>> {
		let origin = self
			.window
			.get::<ThreadRecords, _>(move |records| {
				records.post(post).and_then(|post| post.origin().cloned())
			})
			.await?;
		if let Some(origin) = origin {
			return self.link.address.post_of(&origin).xok();
		}
		let post = SentPost::path_of(&self.window, post).await?;
		self.tables
			.table::<SentPost>()
			.scan_index("by_post", IndexScan::default().eq([post.to_string()]))
			.await?
			.rows
			.into_iter()
			.find(|sent| sent.address == self.link.address && sent.part == 0)
			.map(|sent| sent.sent_as)
			.xok()
	}

	/// Store every window of the thread, the one holding its agent among them:
	/// only the window that made a post ever writes it.
	async fn flush(&self) -> Result {
		let thread = self.link.thread;
		let world = self.window.world();
		let windows = world
			.with(move |world: &mut World| {
				world.with_state::<ThreadWindows, _>(|windows| {
					windows.of(thread, Entity::PLACEHOLDER).collect::<Vec<_>>()
				})
			})
			.await;
		for window in windows {
			ThreadStore::flush(&world.entity(window)).await?;
		}
		OK
	}

	/// How long until it must look again, `None` once it is time to leave.
	async fn stays_for(&mut self) -> Result<Option<Duration>> {
		let (is_open, newest) = self
			.window
			.get::<ThreadRecords, _>(|records| {
				let newest = records.last_post().map(LoadedPost::created);
				(OutgoingPost::is_turn_open(records), newest)
			})
			.await?;
		if is_open {
			self.show_typing().await;
			return Ok(Some(Self::TYPING));
		}
		self.typed = None;
		let since = newest
			.map_or(0, |newest| newest.millis())
			.max(self.opened.millis());
		let quiet = (Timestamp::now().millis() - since).max(0) as u64;
		self.idle
			.checked_sub(Duration::from_millis(quiet))
			.filter(|left| !left.is_zero())
			.xok()
	}

	/// Best effort, where the product can.
	async fn show_typing(&mut self) {
		let now = Timestamp::now();
		let is_shown = self.typed.is_some_and(|typed| {
			now.millis() - typed.millis() < Self::TYPING.as_millis() as i64
		});
		if is_shown {
			return;
		}
		self.typed = Some(now);
		let shown = async {
			let product = self.product().await?;
			let answers = product
				.get_cloned::<PostArrivals>()
				.await
				.unwrap_or_default();
			let threads = VendorThreads::of(&product).await?;
			// nobody is typing where nothing will be sent
			if answers.answer == AnswerFor::Nobody
				|| !threads.supports(VendorThreadAbility::ShowTyping)
			{
				return OK;
			}
			threads.show_typing(self.link.address.thread.clone()).await
		}
		.await;
		if let Err(err) = shown {
			debug!("not shown as typing in `{}`: {err}", self.link.address);
		}
	}

	/// The held thread's own linger follows.
	async fn leave(mut self) -> Result {
		ThreadStore::flush(&self.window).await?;
		self.link.open = false;
		self.store_link().await?;
		self.window.despawn().await
	}

	async fn store_link(&self) -> Result {
		self.tables
			.table::<VendorThreadLink>()
			.put(self.link.clone())
			.await?;
		OK
	}

	async fn product(&self) -> Result<AsyncEntity> {
		let address = &self.link.address;
		address
			.product_tag(self.window.world())
			.await
			.ok_or_else(|| {
				bevyhow!(
					"no `{}` of the account `{}` is declared, or it has not landed",
					address.product,
					address.account
				)
			})
	}
}

/// What one post of a thread asks of its vendor.
#[derive(Debug, Clone, PartialEq)]
enum OutgoingPost {
	Say(LoadedPost),
	/// A model failed, which nobody there is told more of, its error parked.
	Failed {
		error: String,
	},
	Edit {
		post: PostId,
		text: String,
	},
	Delete {
		post: PostId,
	},
}

impl OutgoingPost {
	/// Each post after `sent` in order, with what is sent for it, up to the
	/// first still being written that will be.
	///
	/// Never a seed, an interrupted post, reasoning, a call or its output, nor
	/// what came from the vendor or was already sent to it.
	fn due(
		records: &ThreadRecords,
		sent: Option<PostId>,
		answer: AnswerFor,
	) -> Vec<(PostId, Option<Self>)> {
		let mut due = Vec::new();
		for post in records.posts_since(sent.max(records.seed())) {
			let is_sent = post.origin().is_none()
				&& records
					.actor(post.author())
					.is_ok_and(|author| answer.sends(author.role()));
			if is_sent && Self::is_said(post) && post.in_progress() {
				break;
			}
			let outgoing = is_sent.then(|| Self::of(records, post)).flatten();
			due.push((post.id(), outgoing));
		}
		due
	}

	fn of(records: &ThreadRecords, post: &LoadedPost) -> Option<Self> {
		if post.status() != PostStatus::Completed {
			return None;
		}
		// what an edit or a deletion is about, unless the vendor made it
		let subject = || {
			records
				.post(post.subject()?)
				.filter(|subject| subject.origin().is_none())
		};
		if post.is::<ResponseError>() {
			Some(Self::Failed {
				error: post.text().unwrap_or_default().to_string(),
			})
		} else if post.is::<PostEdited>() {
			let subject = subject().filter(|post| !post.is_deleted())?;
			Some(Self::Edit {
				post: subject.id(),
				text: subject.text()?.to_string(),
			})
		} else if post.is::<PostDeleted>() {
			Some(Self::Delete {
				post: subject()?.id(),
			})
		} else {
			let is_blank =
				post.text().is_some_and(|text| text.trim().is_empty());
			(Self::is_said(post) && !is_blank).then(|| Self::Say(post.clone()))
		}
	}

	fn is_said(post: &LoadedPost) -> bool {
		post.is::<PostText>()
			|| post.is::<Refusal>()
			|| post.is::<PostLink>()
			|| post.is::<Attachments>()
	}

	/// Whether an agent is still at work: something is being written, or its
	/// last word is one that another follows.
	fn is_turn_open(records: &ThreadRecords) -> bool {
		records.in_progress().next().is_some()
			|| records.last_word().is_some_and(|post| {
				post.is::<ToolCall>()
					|| post.is::<ToolOutput>()
					|| post.is_reasoning()
			})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// A thread of Ann and an agent.
	struct Talk {
		records: ThreadRecords,
		thread: ThreadId,
		agent: ActorId,
		ann: ActorId,
	}

	impl Talk {
		fn new() -> Self {
			let mut records = ThreadRecords::new();
			let agent = records.insert_actor(ThreadActor::agent());
			let ann = records.insert_actor(ThreadActor::new_with_id(
				VendorActor::id("slack", "U1").unwrap(),
				"Ann",
				ActorRole::User,
			));
			Self {
				records,
				thread: ThreadId::now(),
				agent,
				ann,
			}
		}

		fn say(
			&mut self,
			author: &ActorId,
			text: &str,
			status: PostStatus,
		) -> PostId {
			let post =
				AgentPost::new_text(author.clone(), self.thread, text, status);
			self.push(post)
		}

		fn push(&mut self, post: LoadedPost) -> PostId {
			let id = post.id();
			self.records.upsert_post(post);
			id
		}

		/// The texts sent for `answer` after `sent`.
		fn sent(&self, sent: Option<PostId>, answer: AnswerFor) -> Vec<String> {
			OutgoingPost::due(&self.records, sent, answer)
				.into_iter()
				.filter_map(|(_, outgoing)| match outgoing? {
					OutgoingPost::Say(post) => post.text().map(str::to_string),
					other => Some(format!("{other:?}")),
				})
				.collect()
		}
	}

	#[beet::test]
	fn sends_what_its_agents_say() {
		let mut talk = Talk::new();
		let (agent, ann) = (talk.agent.clone(), talk.ann.clone());
		talk.push(
			AgentPost::new_text(
				ann.clone(),
				talk.thread,
				"are you open?",
				PostStatus::Completed,
			)
			.with_origin("slack/work/C123/1"),
		);
		let first = talk.say(&agent, "let me look", PostStatus::Completed);
		talk.say(&agent, "I was cut", PostStatus::Interrupted);
		talk.say(&ann, "from a page", PostStatus::Completed);
		talk.say(&agent, "yes", PostStatus::Completed);
		talk.sent(None, AnswerFor::Agents)
			.xpect_eq(vec!["let me look".to_string(), "yes".into()]);
		talk.sent(Some(first), AnswerFor::Agents)
			.xpect_eq(vec!["yes".to_string()]);
		talk.sent(None, AnswerFor::Everyone).xpect_eq(vec![
			"let me look".to_string(),
			"from a page".into(),
			"yes".into(),
		]);
		talk.sent(None, AnswerFor::Nobody).is_empty().xpect_true();
	}

	/// One still being written holds back those after it, which are sent in
	/// order once it completes.
	#[beet::test]
	fn sends_in_order() {
		let mut talk = Talk::new();
		let agent = talk.agent.clone();
		talk.say(&agent, "one", PostStatus::Completed);
		talk.say(&agent, "tw", PostStatus::InProgress);
		talk.say(&agent, "three", PostStatus::Completed);
		talk.sent(None, AnswerFor::Agents)
			.xpect_eq(vec!["one".to_string()]);
		OutgoingPost::is_turn_open(&talk.records).xpect_true();
	}

	#[beet::test]
	fn a_failure_tells_nobody_why() {
		let mut talk = Talk::new();
		let failed = AgentPost::new_error(
			talk.agent.clone(),
			talk.thread,
			"401 from the provider",
			PostStatus::Completed,
		);
		talk.push(failed);
		// its error is kept for `changes/failed`
		talk.sent(None, AnswerFor::Agents)
			.remove(0)
			.as_str()
			.xpect_contains("401 from the provider");
		VendorThreadOutbox::NO_ANSWER.contains("401").xpect_false();
	}

	#[beet::test]
	fn rows_are_found_by_what_they_name() {
		let address = VendorThreadAddress {
			product: "slack".into(),
			account: "work".into(),
			thread: VendorThreadId::parse("C123").unwrap(),
		};
		let sent = SentPost {
			address: address.clone(),
			sent_as: VendorPostId::parse("1700.1").unwrap(),
			post: Thread::new("Sent").post_path(PostId::now()).unwrap(),
			part: 0,
		};
		sent.key().to_string().xpect_eq("slack/work/C123/1700.1");
		VendorThreadLink {
			address,
			thread: ThreadId::now(),
			sent: None,
			open: true,
		}
		.key()
		.to_string()
		.xpect_eq("slack/work/C123");
	}
}
