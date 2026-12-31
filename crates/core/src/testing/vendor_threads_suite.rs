//! The suite of [`VendorThreads`].
use super::*;
use crate::prelude::*;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;

/// What a mock holds for the suite of [`VendorThreads`].
///
/// Each list is compared whole, so it names everything its method answers and
/// nothing else.
#[derive(Debug, Clone)]
pub struct VendorThreadMockIds {
	/// A thread the account may send to, holding [`posts`](Self::posts).
	pub thread: VendorThreadId,
	/// What was said in the thread, in the order it was said and by nobody but
	/// others: at least three pages of it where the product has
	/// [`OlderHistory`](VendorThreadAbility::OlderHistory). Where the adapter
	/// itself drops what is not said, ie a notice that somebody joined, one
	/// page before the last is nothing but those, so it answers an empty page.
	pub posts: Vec<VendorPostId>,
	/// The one of [`posts`](Self::posts) with a file, and that file's bytes.
	pub file: Option<(VendorPostId, Vec<u8>)>,
	/// Every thread the account is in, subthreads left out.
	pub threads: Vec<VendorThreadId>,
	/// Everybody in the thread, the account among them where its vendor says
	/// so.
	pub actors: Vec<ActorId>,
	/// Somebody a direct thread can be opened with, there being none yet.
	pub person: ActorId,
}

impl ContractSuite for VendorThreads {
	type MockIds = VendorThreadMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = VendorThreadSuite {
				checks: ContractChecks::new(&mock),
				mock,
				handle,
				ids,
			};
			// what the mock holds is compared before anything is added to it
			suite.histories().await?;
			suite.listings().await?;
			suite.sends().await?;
			suite.abilities().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct VendorThreadSuite {
	checks: ContractChecks,
	mock: MockTransport,
	handle: VendorThreads,
	ids: VendorThreadMockIds,
}

impl VendorThreadSuite {
	/// What was said is read newest page first, each page in the order it was
	/// said, and whole.
	async fn histories(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let newest = checks
			.ability(
				"history",
				self.has(VendorThreadAbility::History),
				self.history(None),
			)
			.await?;
		let Some(newest) = newest else {
			return OK;
		};
		// 1. the newest page is the end of what was said, in order
		let said = Self::ids_of(&newest.items);
		self.expect(
			"history",
			"newest posts last",
			ids.posts.ends_with(&said),
		)?;
		// 2. the pages before it hold the rest, once each
		if self.has(VendorThreadAbility::OlderHistory) {
			let all =
				checks.pages("history", |page| self.history(page)).await?;
			let mut read = Self::ids_of(&all);
			let mut held = ids.posts.clone();
			read.sort_by(|a, b| a.as_str().cmp(b.as_str()));
			held.sort_by(|a, b| a.as_str().cmp(b.as_str()));
			if read != held {
				bevybail!(
					"`history` read {} of the {} posts its mock holds, or \
					 others",
					read.len(),
					held.len()
				);
			}
			for post in &all {
				VendorActor::vendor_id(
					handle.provider().id(),
					post.author.id(),
				)?;
			}
		} else if said.is_empty() || newest.next.is_some() {
			bevybail!(
				"`history` without `OlderHistory` is its newest page, and that \
				 alone"
			);
		}
		// 3. every way a vendor refuses one
		checks.read("history", || self.history(None)).await?;
		checks
			.missing_parent("history", || self.history(None))
			.await?;
		// 4. a file of it
		let Some((post, bytes)) = &ids.file else {
			return OK;
		};
		let Some(post) = self.find(post).await? else {
			bevybail!("`history` leaves out the post holding a file");
		};
		self.expect_file("history", &post, bytes).await
	}

	/// Threads and people are each listed once.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. the account itself
		let me = checks.ok("me", handle.me().await)?;
		self.expect("me", "kind `Agent`", me.kind() == ThreadActorKind::Agent)?;
		VendorActor::vendor_id(handle.provider().id(), me.id())?;

		// 2. the threads it is in
		let has_list = self.has(VendorThreadAbility::List);
		checks.ability("list", has_list, handle.list(None)).await?;
		if has_list {
			let threads =
				checks.listing("list", |page| handle.list(page)).await?;
			if threads.iter().any(|thread| {
				matches!(thread.kind, VendorThreadKind::Subthread { .. })
			}) {
				bevybail!("`list` holds a subthread, which it leaves out");
			}
			Self::expect_all(
				"list",
				threads.iter().map(|thread| thread.id.as_str()),
				ids.threads.iter().map(VendorThreadId::as_str),
			)?;
			checks.read("list", || handle.list(None)).await?;
		}

		// 3. who is in one
		let has_actors = self.has(VendorThreadAbility::Actors);
		let actors = |page| handle.actors(ids.thread.clone(), page);
		checks.ability("actors", has_actors, actors(None)).await?;
		if has_actors {
			let all = checks.listing("actors", actors).await?;
			Self::expect_all(
				"actors",
				all.iter().map(|actor| actor.id().as_str()),
				ids.actors.iter().map(ActorId::as_str),
			)?;
			checks.read("actors", || actors(None)).await?;
			checks.missing_parent("actors", || actors(None)).await?;
		}
		OK
	}

	/// A text is sent once for each token, whatever becomes of the reply.
	async fn sends(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. read back as the account's own
		let text = Self::text(checks.next_act());
		let sent = self.send(vec![text.clone().into()], None).await?;
		if let Some(post) = self.read_back("send", &sent).await? {
			let me = checks.ok("me", handle.me().await)?;
			self.expect("send", "text", post.text.trim() == text)?;
			self.expect("send", "author", post.author.id() == me.id())?;
		}
		// 2. once
		checks
			.act(
				"send",
				self.has(VendorThreadAbility::Keyed),
				|act, token| {
					handle.send(
						ids.thread.clone(),
						vec![Self::text(act).into()],
						None,
						token,
					)
				},
				|act| self.count(Self::text(act)),
			)
			.await?;
		// 3. to a thread that is not there
		checks
			.missing_parent("send", || {
				handle.send(
					ids.thread.clone(),
					vec!["to nobody".into()],
					None,
					CallToken::mint(),
				)
			})
			.await?;
		self.long_text().await
	}

	/// A text past the limit is refused whole, and goes as several where it is
	/// split.
	async fn long_text(&self) -> Result {
		let limit = self.handle.text_limit();
		let act = Self::text(self.checks.next_act());
		let mut long = act.clone();
		// the length a vendor without a limit is never held to
		while limit.exceeded_by(&long).is_none() {
			if long.len() > 200_000 {
				return OK;
			}
			long.push_str(&" and more".repeat(1 + long.len() / 16));
		}
		let send = |token| {
			self.handle.send(
				self.ids.thread.clone(),
				vec![long.clone().into()],
				None,
				token,
			)
		};
		match send(CallToken::mint()).await {
			Err(err)
				if matches!(
					err.downcast_ref::<VendorThreadError>(),
					Some(VendorThreadError::TooLong { .. })
				) => {}
			Err(err) => bevybail!(
				"`send` of a text past its limit answered no `TooLong` but: \
				 {err}"
			),
			Ok(_) => bevybail!("`send` took a text past its own limit"),
		}
		if self.count(act.clone()).await? != 0 {
			bevybail!("`send` refused a text as too long and sent it");
		}
		let sent = self
			.handle
			.send_split(
				self.ids.thread.clone(),
				vec![long.clone().into()],
				None,
				CallToken::mint(),
			)
			.await;
		let sent = self.checks.ok("send in parts", sent)?;
		self.expect("send in parts", "id of each part", sent.len() > 1)
	}

	/// What the product declares works, and what it lacks says so.
	async fn abilities(&self) -> Result {
		self.replies().await?;
		self.files().await?;
		self.revisions().await?;
		self.opens().await?;
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let Some(last) = ids.posts.last() else {
			bevybail!("the thread of the mock holds no post");
		};
		checks
			.ability(
				"mark_read",
				self.has(VendorThreadAbility::MarkRead),
				handle.mark_read(ids.thread.clone(), last.clone()),
			)
			.await?;
		checks
			.ability(
				"show_typing",
				self.has(VendorThreadAbility::ShowTyping),
				handle.show_typing(ids.thread.clone()),
			)
			.await?;
		OK
	}

	/// A reply quotes what it answers.
	async fn replies(&self) -> Result {
		let Some(last) = self.ids.posts.last() else {
			bevybail!("the thread of the mock holds no post");
		};
		let text = Self::text(self.checks.next_act());
		let sent = self
			.checks
			.ability(
				"send as a reply",
				self.has(VendorThreadAbility::ReplyTo),
				self.handle.send(
					self.ids.thread.clone(),
					vec![text.into()],
					Some(last.clone()),
					CallToken::mint(),
				),
			)
			.await?;
		if let Some(sent) = sent
			&& let Some(post) = self.read_back("send as a reply", &sent).await?
		{
			let is_reply = post.reply_to.as_ref() == Some(last);
			self.expect("send as a reply", "post replied to", is_reply)?;
		}
		OK
	}

	/// A file arrives whole beside its words.
	async fn files(&self) -> Result {
		let bytes = b"\x89PNG\r\n\x1a\nconformance".to_vec();
		let text = Self::text(self.checks.next_act());
		let file = IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: bytes.clone(),
			file_stem: Some("conformance".into()),
		};
		let sent = self
			.checks
			.ability(
				"send a file",
				self.has(VendorThreadAbility::SendFiles),
				self.handle.send(
					self.ids.thread.clone(),
					vec![text.into(), file],
					None,
					CallToken::mint(),
				),
			)
			.await?;
		let Some(sent) = sent else {
			return OK;
		};
		// a vendor may make the words and the file two posts, or one
		for id in &sent {
			if let Some(post) = self.find(id).await?
				&& !post.files.is_empty()
			{
				return self.expect_file("send a file", &post, &bytes).await;
			}
		}
		match self.has(VendorThreadAbility::History) {
			true => bevybail!("`send a file` did not give its file"),
			false => OK,
		}
	}

	/// A post the account sent takes other words, and goes.
	async fn revisions(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let has = self.has(VendorThreadAbility::Revise);
		let text = Self::text(checks.next_act());
		let sent = self.send(vec![text.into()], None).await?;
		let Some(post) = sent.first() else {
			bevybail!("`send` answered no id");
		};
		// 1. other words
		let text = Self::text(checks.next_act());
		checks
			.ability(
				"edit",
				has,
				handle.edit(ids.thread.clone(), post.clone(), text.clone()),
			)
			.await?;
		if has && let Some(post) = self.read_back("edit", &sent).await? {
			self.expect("edit", "text", post.text.trim() == text)?;
		}
		// 2. gone
		checks
			.ability(
				"delete",
				has,
				handle.delete(ids.thread.clone(), post.clone()),
			)
			.await?;
		if has && self.has(VendorThreadAbility::History) {
			let is_gone = self.find(post).await?.is_none();
			self.expect("delete", "absence from the history", is_gone)?;
		}
		OK
	}

	/// The direct thread with somebody is one, however often it is opened.
	async fn opens(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let has = self.has(VendorThreadAbility::Open);
		let open = || handle.open(ids.person.clone());
		let Some(opened) = checks.ability("open", has, open()).await? else {
			return OK;
		};
		let is_direct = opened.kind == VendorThreadKind::Direct;
		self.expect("open", "kind `Direct`", is_direct)?;
		let again = checks.ok("open", open().await)?;
		self.expect("open", "one thread", again.id == opened.id)?;
		let sent = handle.send(
			opened.id,
			vec!["hello".into()],
			None,
			CallToken::mint(),
		);
		checks.ok("send to an opened thread", sent.await)?;
		OK
	}

	// ---- what the checks are made of ----

	fn has(&self, ability: VendorThreadAbility) -> bool {
		self.handle.supports(ability)
	}

	/// The text of the act of this number, which is part of no other's and
	/// written the same in any encoding.
	fn text(act: usize) -> String { format!("conformance{act:04}post") }

	fn history(&self, page: Option<PageCursor>) -> Reply<Paged<VendorPost>> {
		self.handle.history(self.ids.thread.clone(), page)
	}

	async fn send(
		&self,
		posts: Vec<IntoPost>,
		reply_to: Option<VendorPostId>,
	) -> Result<Vec<VendorPostId>> {
		let sent = self
			.handle
			.send(self.ids.thread.clone(), posts, reply_to, CallToken::mint())
			.await;
		let sent = self.checks.ok("send", sent)?;
		match sent.is_empty() {
			true => bevybail!("`send` answered no id"),
			false => sent.xok(),
		}
	}

	/// The first of `sent` as the thread now holds it, `None` where the product
	/// has no history to read it in.
	async fn read_back(
		&self,
		what: &str,
		sent: &[VendorPostId],
	) -> Result<Option<VendorPost>> {
		if !self.has(VendorThreadAbility::History) {
			return None.xok();
		}
		let Some(first) = sent.first() else {
			bevybail!("`{what}` answered no id");
		};
		match self.find(first).await? {
			Some(post) => post.xsome().xok(),
			None => bevybail!("`{what}` answered a post that is not there"),
		}
	}

	async fn find(&self, post: &VendorPostId) -> Result<Option<VendorPost>> {
		let found = self.all().await?.into_iter().find(|held| &held.id == post);
		found.xok()
	}

	/// Everything the history holds, nothing for a product without one.
	async fn all(&self) -> Result<Vec<VendorPost>> {
		if !self.has(VendorThreadAbility::History) {
			return Vec::new().xok();
		}
		let (handle, thread) = (self.handle.clone(), self.ids.thread.clone());
		let mut posts = Box::pin(Paged::stream(move |page| {
			handle.history(thread.clone(), page)
		}));
		let mut all = Vec::new();
		while let Some(post) = posts.next().await {
			all.push(self.checks.ok("history", post)?);
		}
		all.xok()
	}

	/// How many posts hold `text`, by the history or, where there is none, by
	/// what the vendor was sent.
	fn count(&self, text: String) -> Reply<usize> {
		let has_history = self.has(VendorThreadAbility::History);
		if has_history {
			let (handle, thread) =
				(self.handle.clone(), self.ids.thread.clone());
			return Box::pin(async move {
				let mut posts = Box::pin(Paged::stream(move |page| {
					handle.history(thread.clone(), page)
				}));
				let mut count = 0;
				while let Some(post) = posts.next().await {
					count += usize::from(post?.text.contains(&text));
				}
				count.xok()
			});
		}
		let sent = self
			.mock
			.calls()
			.iter()
			.filter(|call| {
				call.body
					.windows(text.len())
					.any(|window| window == text.as_bytes())
			})
			.count();
		// a vendor told twice under one key did it once
		let count = match self.has(VendorThreadAbility::Keyed) {
			true => sent.min(1),
			false => sent,
		};
		Box::pin(async move { count.xok() })
	}

	fn ids_of(posts: &[VendorPost]) -> Vec<VendorPostId> {
		posts.iter().map(|post| post.id.clone()).collect()
	}

	/// The file of `post` reads as `bytes`.
	async fn expect_file(
		&self,
		what: &str,
		post: &VendorPost,
		bytes: &[u8],
	) -> Result {
		let [file] = post.files.as_slice() else {
			bevybail!(
				"`{what}` gave a post of one file {} of them",
				post.files.len()
			);
		};
		let read = self.handle.read_file(file.clone()).await;
		let read = self.checks.ok("read_file", read)?;
		self.expect("read_file", "bytes", read.bytes() == bytes)
	}

	/// `listed` is each of `held` once and nothing else.
	fn expect_all<'a>(
		what: &str,
		listed: impl Iterator<Item = &'a str>,
		held: impl Iterator<Item = &'a str>,
	) -> Result {
		let mut listed = listed.collect::<Vec<_>>();
		let mut held = held.collect::<Vec<_>>();
		listed.sort();
		held.sort();
		match listed == held {
			true => OK,
			false => bevybail!(
				"`{what}` listed {listed:?}, where its mock holds {held:?}"
			),
		}
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use std::sync::Arc;
	use std::sync::Mutex;

	// ---- the adapter ----

	/// An account of a vendor whose people talk in rooms.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = VendorAccount::on_insert::<BurrowAccount>)]
	struct BurrowAccount {
		name: SmolStr,
		secret: SmolStr,
	}

	impl VendorAccountProvider for BurrowAccount {
		fn vendor(&self) -> &'static str { "burrow" }
		fn name(&self) -> &SmolStr { &self.name }
		fn secret(&self) -> &SmolStr { &self.secret }
		fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
			VendorSignIn::Key(KeyPlacement::Bearer).xok()
		}
		fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
			ApiClient::new("burrow", base()?, auth, StatusReader).xok()
		}
		fn identity(&self, _: ApiClient) -> Reply<VendorAccountIdentity> {
			Box::pin(async { VendorAccountIdentity::default().xok() })
		}
	}

	fn base() -> Result<Url> { Url::parse("https://burrow.example.com/v1") }

	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<Burrow>)]
	struct Burrow {
		#[entities]
		account: Entity,
		#[reflect(default)]
		plan: BurrowPlan,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
		#[reflect(default)]
		watch: Vec<SmolStr>,
	}

	/// What the vendor sells, and two ways of getting it wrong.
	#[derive(Debug, Default, Clone, Copy, PartialEq, Reflect)]
	#[reflect(Default)]
	enum BurrowPlan {
		/// Everything a vendor may have.
		#[default]
		Whole,
		/// A send and nothing else, under no key.
		Bare,
		/// [`Whole`](Self::Whole), a page answered as the vendor lists it, the
		/// newest first.
		Backwards,
		/// [`Bare`](Self::Bare), sent again whenever a reply is lost.
		Careless,
	}

	impl BurrowPlan {
		fn is_whole(&self) -> bool {
			matches!(self, Self::Whole | Self::Backwards)
		}
	}

	impl ProductTag for Burrow {
		const ID: &'static str = "burrow";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn watch(&self) -> &[SmolStr] { &self.watch }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(base()?, Audience::Account, StatusReader)?;
			mount.contract(VendorThreads::new(BurrowThreads {
				api,
				plan: self.plan,
			}))
		}
	}

	/// Something said as the vendor writes it, a joining having no text.
	#[derive(Debug, Default, Clone, Serialize, Deserialize)]
	#[serde(default)]
	struct Said {
		id: usize,
		by: String,
		text: Option<String>,
		file: Option<Vec<u8>>,
		reply_to: Option<usize>,
		key: Option<String>,
	}

	#[derive(Clone)]
	struct BurrowThreads {
		api: ApiClient,
		plan: BurrowPlan,
	}

	impl BurrowThreads {
		async fn ask<T: DeserializeOwned>(
			api: ApiClient,
			request: Request,
			resend: Resend,
		) -> Result<T> {
			api.send("ask", request, resend).await?.json::<T>()
		}

		fn actor(id: &str) -> Result<ThreadActor> {
			let kind = match id {
				"mole" => ThreadActorKind::Agent,
				_ => ThreadActorKind::User,
			};
			ThreadActor::new_with_id(VendorActor::id("burrow", id)?, id, kind)
				.xok()
		}

		fn post(thread: &VendorThreadId, said: Said) -> Result<VendorPost> {
			let id = said.id.to_string();
			VendorPost {
				id: VendorPostId::parse(&id)?,
				author: Self::actor(&said.by)?,
				text: said.text.unwrap_or_default(),
				files: said
					.file
					.map(|file| VendorFile {
						reference: format!("{thread}/{id}").into(),
						name: None,
						media_type: None,
						size: Some(file.len() as u64),
					})
					.into_iter()
					.collect(),
				sent: Timestamp::from_secs(said.id as i64),
				reply_to: said
					.reply_to
					.map(|post| VendorPostId::parse(&post.to_string()))
					.transpose()?,
				thread: None,
			}
			.xok()
		}
	}

	impl ProductProvider for BurrowThreads {
		fn id(&self) -> &'static str { "burrow" }
		fn describe(&self) -> String { "burrow".into() }
	}

	impl VendorThreadProvider for BurrowThreads {
		fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
			match (self.plan.is_whole(), ability) {
				(true, VendorThreadAbility::TellsRevisions) => {
					Some("it is only asked")
				}
				(true, _) => None,
				(false, _) => Some("the bare plan sends and no more"),
			}
		}
		fn text_limit(&self) -> TextLimit {
			TextLimit {
				chars: 100,
				..default()
			}
		}
		fn me(&self) -> Reply<ThreadActor> {
			Box::pin(async { Self::actor("mole") })
		}
		fn send(
			&self,
			thread: VendorThreadId,
			posts: Vec<IntoPost>,
			reply_to: Option<VendorPostId>,
			token: CallToken,
		) -> Reply<Vec<VendorPostId>> {
			let (api, plan) = (self.api.clone(), self.plan);
			let limit = self.text_limit();
			Box::pin(async move {
				let mut said = Said::default();
				for post in posts {
					match post {
						IntoPost::Text(text) => {
							if let Some(found) = limit.exceeded_by(&text) {
								return Err(VendorThreadError::TooLong {
									limit,
									found,
								}
								.into());
							}
							said.text = Some(text);
						}
						IntoPost::Bytes { bytes, .. } => {
							said.file = Some(bytes)
						}
						_ => bevybail!("a test sends no such thing"),
					}
				}
				said.reply_to = reply_to
					.map(|post| post.as_str().parse::<usize>())
					.transpose()?;
				let resend = match plan {
					BurrowPlan::Whole | BurrowPlan::Backwards => {
						said.key = Some(token.vendor_key().to_string());
						Resend::Keyed {
							until: Timestamp::now()
								+ Duration::from_secs(3_600),
						}
					}
					BurrowPlan::Bare => Resend::Once {
						look: "look in the room",
					},
					BurrowPlan::Careless => Resend::Safe,
				};
				let request = Request::post(format!("rooms/{thread}/posts"))
					.with_json_body(&said)?;
				let said = Self::ask::<Said>(api, request, resend).await?;
				vec![VendorPostId::parse(&said.id.to_string())?].xok()
			})
		}
		fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
			let api = self.api.clone();
			let (room, post) =
				file.reference.split_once('/').unwrap_or_default();
			let request = Request::get(format!("rooms/{room}/posts/{post}"));
			Box::pin(async move {
				let said =
					Self::ask::<Said>(api, request, Resend::Safe).await?;
				MediaBytes::new_octet(said.file.unwrap_or_default()).xok()
			})
		}
		fn list(&self, _: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
			let api = self.api.clone();
			Box::pin(async move {
				let request = Request::get("rooms");
				Self::ask::<Vec<String>>(api, request, Resend::Safe)
					.await?
					.iter()
					.map(|room| {
						VendorThread {
							id: VendorThreadId::parse(room)?,
							name: Some(room.as_str().into()),
							kind: VendorThreadKind::Channel,
						}
						.xok()
					})
					.collect::<Result<Vec<_>>>()?
					.xmap(Paged::whole)
					.xok()
			})
		}
		/// The vendor lists newest first, and those who joined among them.
		fn history(
			&self,
			thread: VendorThreadId,
			page: Option<PageCursor>,
		) -> Reply<Paged<VendorPost>> {
			let (api, plan) = (self.api.clone(), self.plan);
			Box::pin(async move {
				let mut request = Request::get(format!("rooms/{thread}/posts"));
				if let Some(page) = page {
					request = request.with_param("before", page.as_str());
				}
				let mut said =
					Self::ask::<Vec<Said>>(api, request, Resend::Safe).await?;
				let next = said
					.last()
					.filter(|last| last.id > 1)
					.map(|last| PageCursor::new(last.id.to_string()));
				if plan != BurrowPlan::Backwards {
					said.reverse();
				}
				Paged {
					items: said
						.into_iter()
						.filter(|said| said.text.is_some())
						.map(|said| Self::post(&thread, said))
						.collect::<Result<Vec<_>>>()?,
					next,
				}
				.xok()
			})
		}
		fn actors(
			&self,
			thread: VendorThreadId,
			_: Option<PageCursor>,
		) -> Reply<Paged<ThreadActor>> {
			let api = self.api.clone();
			Box::pin(async move {
				let request = Request::get(format!("rooms/{thread}/people"));
				Self::ask::<Vec<String>>(api, request, Resend::Safe)
					.await?
					.iter()
					.map(|person| Self::actor(person))
					.collect::<Result<Vec<_>>>()?
					.xmap(Paged::whole)
					.xok()
			})
		}
		fn open(&self, actor: ActorId) -> Reply<VendorThread> {
			let api = self.api.clone();
			Box::pin(async move {
				let person = VendorActor::vendor_id("burrow", &actor)?;
				let request = Request::put(format!("people/{person}/room"));
				let room =
					Self::ask::<String>(api, request, Resend::Safe).await?;
				VendorThread {
					id: VendorThreadId::parse(&room)?,
					name: None,
					kind: VendorThreadKind::Direct,
				}
				.xok()
			})
		}
		fn edit(
			&self,
			thread: VendorThreadId,
			post: VendorPostId,
			text: String,
		) -> Reply {
			let api = self.api.clone();
			Box::pin(async move {
				let request =
					Request::patch(format!("rooms/{thread}/posts/{post}"))
						.with_json_body(&text)?;
				api.send("edit", request, Resend::Safe).await?;
				OK
			})
		}
		fn delete(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
			let api = self.api.clone();
			Box::pin(async move {
				let request =
					Request::delete(format!("rooms/{thread}/posts/{post}"));
				api.send("delete", request, Resend::Safe).await?;
				OK
			})
		}
		fn mark_read(&self, thread: VendorThreadId, _: VendorPostId) -> Reply {
			self.show_typing(thread)
		}
		fn show_typing(&self, thread: VendorThreadId) -> Reply {
			let api = self.api.clone();
			Box::pin(async move {
				let request = Request::put(format!("rooms/{thread}/typing"));
				api.send("type", request, Resend::Safe).await?;
				OK
			})
		}
	}

	// ---- its mock ----

	/// A burrow of two rooms, the first holding ten posts, three to a page.
	#[derive(Clone)]
	struct BurrowMock(Arc<Mutex<BTreeMap<String, Vec<Said>>>>);

	impl Default for BurrowMock {
		fn default() -> Self {
			let hall = (1..=10)
				.map(|id| Said {
					id,
					by: "wren".into(),
					// everybody of the second page joined and said nothing
					text: (!(5..=7).contains(&id))
						.then(|| format!("said {id}")),
					file: (id == 2).then(|| vec![1, 2, 3]),
					..default()
				})
				.collect();
			let rooms = BTreeMap::from([
				("hall".to_string(), hall),
				("larder".to_string(), Vec::new()),
			]);
			Self(Arc::new(Mutex::new(rooms)))
		}
	}

	impl BurrowMock {
		fn ids() -> VendorThreadMockIds {
			let post =
				|id: usize| VendorPostId::parse(&id.to_string()).unwrap();
			let actor = |id| VendorActor::id("burrow", id).unwrap();
			VendorThreadMockIds {
				thread: VendorThreadId::parse("hall").unwrap(),
				posts: [1, 2, 3, 4, 8, 9, 10].map(post).to_vec(),
				file: Some((post(2), vec![1, 2, 3])),
				threads: ["hall", "larder"]
					.map(|room| VendorThreadId::parse(room).unwrap())
					.to_vec(),
				actors: vec![actor("wren"), actor("mole")],
				person: actor("wren"),
			}
		}

		fn reply(&self, parts: &RequestParts, body: &[u8]) -> Result<Response> {
			let mut rooms = self.0.lock().unwrap();
			let path = parts
				.url()
				.path()
				.iter()
				.map(SmolStr::as_str)
				.collect::<Vec<_>>();
			match (*parts.method(), path.as_slice()) {
				(HttpMethod::Get, ["v1", "rooms"]) => {
					let listed = rooms
						.keys()
						.filter(|room| !room.starts_with("with-"))
						.collect::<Vec<_>>();
					Response::with_json(&listed)
				}
				(HttpMethod::Get, ["v1", "rooms", _, "people"]) => {
					Response::with_json(&["mole", "wren"])
				}
				(HttpMethod::Put, ["v1", "rooms", _, "typing"]) => {
					Response::ok().xok()
				}
				(HttpMethod::Put, ["v1", "people", person, "room"]) => {
					let room = format!("with-{person}");
					rooms.entry(room.clone()).or_default();
					Response::with_json(&room)
				}
				(method, ["v1", "rooms", room, "posts", rest @ ..]) => {
					let Some(posts) = rooms.get_mut(*room) else {
						return Response::not_found().xok();
					};
					match (method, rest) {
						(HttpMethod::Get, []) => {
							let before = parts
								.get_param("before")
								.and_then(|before| before.parse().ok())
								.unwrap_or(usize::MAX);
							let page = posts
								.iter()
								.rev()
								.filter(|said| said.id < before)
								.take(3)
								.collect::<Vec<_>>();
							Response::with_json(&page)
						}
						(HttpMethod::Post, []) => {
							let said = serde_json::from_slice::<Said>(body)?;
							let made = posts.iter().find(|made| {
								made.key.is_some() && made.key == said.key
							});
							if let Some(made) = made {
								return Response::with_json(made);
							}
							posts.push(Said {
								id: posts.last().map_or(0, |last| last.id) + 1,
								by: "mole".into(),
								..said
							});
							Response::with_json(posts.last().unwrap())
						}
						(method, [id]) => {
							let id = id.parse::<usize>()?;
							let Some(index) =
								posts.iter().position(|said| said.id == id)
							else {
								return Response::not_found().xok();
							};
							match method {
								HttpMethod::Delete => {
									posts.remove(index);
									return Response::ok().xok();
								}
								HttpMethod::Patch => {
									posts[index].text =
										Some(serde_json::from_slice(body)?);
								}
								_ => {}
							}
							Response::with_json(&posts[index])
						}
						_ => Response::not_found().xok(),
					}
				}
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for BurrowMock {
		fn install(&self, app: &mut App) {
			app.register_type::<BurrowAccount>()
				.register_type::<Burrow>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				this.reply(&parts, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			match refusal {
				MockRefusal::LapsedToken => StatusCode::UNAUTHORIZED,
				MockRefusal::RefusedScope | MockRefusal::Forbidden => {
					StatusCode::FORBIDDEN
				}
				MockRefusal::NotFound => StatusCode::NOT_FOUND,
				MockRefusal::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
				MockRefusal::Throttled { wait } => {
					return Response::from_status(
						StatusCode::TOO_MANY_REQUESTS,
					)
					.with_header("retry-after", &wait.as_secs().to_string())
					.xsome();
				}
				// neither is in its documentation
				MockRefusal::CursorExpired | MockRefusal::QuotaSpent => {
					return None;
				}
			}
			.xmap(Response::from_status)
			.xsome()
		}
		fn happen(&self, _: MockEvent) {}
	}

	// ---- its suite ----

	async fn run(plan: &str) -> Result {
		let scene = format!(
			r#"
<BurrowAccount bx:ref="home" name="home" secret="BURROW"/>
<Router>
	<Burrow account=$entity:home plan={plan}/>
</Router>
"#
		);
		MockTransport::new(BurrowMock::default())
			.run(&scene, |scene| async move {
				let threads = scene.handle::<VendorThreads>().await?;
				let ids = BurrowMock::ids();
				VendorThreads::run(threads, scene.mock.clone(), ids).await
			})
			.await
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn conforms_with_everything() { run("Whole").await.unwrap(); }

	/// A vendor that only takes what it is sent, which no history shows.
	#[beet::test(timeout_ms = 30_000)]
	async fn conforms_with_a_send_alone() { run("Bare").await.unwrap(); }

	/// One that sends again when its reply is lost is found out.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_careless_adapter() {
		run("Careless")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("happened 2 times");
	}

	/// So is one that answers a page as its vendor lists it.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_history_told_backwards() {
		run("Backwards")
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("newest posts last");
	}
}
