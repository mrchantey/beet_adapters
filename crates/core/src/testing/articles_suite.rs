//! The suite of [`ArticleSite`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// What a mock holds for the suite of [`ArticleSite`].
#[derive(Debug, Clone)]
pub struct ArticleMockIds {
	/// Every article the listing answers, over at least three pages and one in
	/// each state the product tells apart.
	pub articles: Vec<ArticleEntry>,
	/// An id of the vendor's own shape that no article has.
	pub missing: ArticleId,
	/// An image the product takes.
	pub image: MediaBytes,
	/// Whether the vendor itself honors the token of a create.
	pub is_keyed: bool,
}

impl ContractSuite for ArticleSite {
	type MockIds = ArticleMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = ArticleSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
				acted_on: default(),
			};
			suite.reads().await?;
			suite.missing().await?;
			suite.creates().await?;
			suite.keeps_fields().await?;
			suite.finds_by_slug().await?;
			suite.updates().await?;
			suite.publishes().await?;
			suite.schedules().await?;
			suite.unpublishes().await?;
			suite.removes().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct ArticleSuite {
	checks: ContractChecks,
	handle: ArticleSite,
	ids: ArticleMockIds,
	/// The article each act was made ready with, so none is looked for by the
	/// act itself.
	acted_on: Arc<Mutex<HashMap<usize, ArticleId>>>,
}

impl ArticleSuite {
	/// Every article is listed once, and reads alone as it is listed.
	async fn reads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let all = checks.pages("list", |page| handle.list(page)).await?;
		if all.len() != ids.articles.len() {
			bevybail!(
				"`list` answered {} articles of the {} there are",
				all.len(),
				ids.articles.len()
			);
		}
		for article in &ids.articles {
			if !all.contains(article) {
				bevybail!("`list` did not answer {article:?}");
			}
		}
		checks.read("list", || handle.list(None)).await?;
		for article in self.one_of_each() {
			let read = handle.get(article.id.clone()).await;
			if checks.ok("get", read)?.as_ref() != Some(&article) {
				bevybail!("`get` did not answer {article:?} as it is listed");
			}
		}
		let Some(article) = ids.articles.first() else {
			bevybail!("give the mock articles");
		};
		checks.read("get", || handle.get(article.id.clone())).await
	}

	/// An article not there is none to read, and an error to act on.
	async fn missing(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let missing = || ids.missing.clone();
		let read = checks.ok("get", handle.get(missing()).await)?;
		self.expect("get", "`None` for a missing article", read.is_none())?;
		checks.missing("get", || handle.get(missing())).await?;
		let slug = Self::slug(checks.next_act());
		for (what, is_refused) in [
			(
				"update",
				handle.update(missing(), self.article(slug)).await.is_err(),
			),
			(
				"publish",
				handle.publish(missing(), PublishTime::Now).await.is_err(),
			),
			("unpublish", handle.unpublish(missing()).await.is_err()),
		] {
			self.expect(what, "refusal of a missing article", is_refused)?;
		}
		OK
	}

	/// An article is created once, where no reader sees it.
	async fn creates(&self) -> Result {
		let article = self.create(self.checks.next_act()).await?;
		let is_hidden = article.state == ArticleState::Unpublished;
		self.expect("create", "`Unpublished`", is_hidden)?;
		self.is_held(&article).await?;
		let is_listed = self.count(article.slug.clone()).await? == 1;
		self.expect("create", "place in the listing", is_listed)?;
		self.checks
			.act(
				"create",
				self.ids.is_keyed,
				|act, token| {
					self.handle.create(self.article(Self::slug(act)), token)
				},
				|act| self.count(Self::slug(act)),
			)
			.await
	}

	/// A summary and a cover are kept, or refused where the site has none.
	async fn keeps_fields(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. a summary
		let mut article = self.article(Self::slug(checks.next_act()));
		article.meta.description = Some("Every bed, in flower".into());
		checks
			.ability(
				"create, with a description",
				handle.supports(ArticleAbility::Summary),
				handle.create(article, CallToken::mint()),
			)
			.await?;
		// 2. an image, and one as the cover
		let alt_text = "Tulips & a <small> gate".to_string();
		let uploaded = handle.upload_image(ids.image.clone(), alt_text.clone());
		let image = checks.ok("upload_image", uploaded.await)?;
		let is_told = image.alt_text == alt_text && !image.id.is_empty();
		self.expect("upload_image", "id and alternative text", is_told)?;
		let is_found = image.url.is_external();
		self.expect("upload_image", "whole address", is_found)?;
		let mut article = self.article(Self::slug(checks.next_act()));
		article.cover = Some(image);
		checks
			.ability(
				"create, with a cover",
				handle.supports(ArticleAbility::Cover),
				handle.create(article, CallToken::mint()),
			)
			.await?;
		OK
	}

	/// An article saved again is the one updated, so a slug the site would
	/// rewrite is refused and never kept as another.
	async fn finds_by_slug(&self) -> Result {
		let act = self.checks.next_act();
		for slug in [
			Self::slug(act),
			format!("{}_Mixed-Case", Self::slug(act)).into(),
			format!("caf\u{e9}-{act}").into(),
			format!("\u{5ead}\u{5712}-{act}").into(),
		] {
			let save = || self.handle.save(self.article(slug.clone()), false);
			let Ok(first) = save().await else {
				// refused, which leaves nothing behind
				let is_unheld = self.count(slug.clone()).await? == 0;
				self.expect("save", "refusal before saving", is_unheld)?;
				continue;
			};
			let again = self.checks.ok("save", save().await)?;
			if first.slug != slug || first.id != again.id {
				bevybail!(
					"`save` at `{slug}` was kept at `{}`, and saved again was \
					 another article: refuse a slug the site rewrites",
					first.slug
				);
			}
		}
		// the plain one is what every site takes
		let is_held = self.count(Self::slug(act)).await? == 1;
		self.expect("save", "article at a plain slug", is_held)
	}

	/// Every field is replaced, and what readers see of it kept.
	async fn updates(&self) -> Result {
		let Self { checks, handle, .. } = self;
		let mut states = vec![None, Some(PublishTime::Now)];
		if handle.supports(ArticleAbility::Schedule) {
			states.push(Some(PublishTime::At(Self::later(1))));
		}
		for time in states {
			let act = checks.next_act();
			let mut held = self.create(act).await?;
			if let Some(time) = time {
				let published = handle.publish(held.id, time).await;
				held = checks.ok("publish", published)?;
			}
			let mut article = self.article(Self::slug(act));
			article.meta.title = Some("Roses & <thorns>".into());
			let updated = handle.update(held.id.clone(), article).await;
			let updated = checks.ok("update", updated)?;
			let is_same = updated.id == held.id && updated.slug == held.slug;
			self.expect("update", "article, where it was", is_same)?;
			let is_titled = updated.title == "Roses & <thorns>";
			self.expect("update", "title", is_titled)?;
			if updated.state != held.state {
				bevybail!(
					"`update` made an article that was {:?} {:?}",
					held.state,
					updated.state
				);
			}
			self.is_held(&updated).await?;
		}
		// with any one of its replies spoiled
		let retitled = |act| {
			let mut article = self.article(Self::slug(act));
			article.meta.title = Some("Retitled".into());
			article
		};
		checks
			.settles(
				"update",
				|act| self.ready(act, false),
				|act| handle.update(self.acted_on(act), retitled(act)),
				|act| self.holds(act, |article| article.title == "Retitled"),
			)
			.await
	}

	/// An article goes out at once, however often it is asked.
	async fn publishes(&self) -> Result {
		let article = self.create(self.checks.next_act()).await?;
		for _ in 0..2 {
			let published = self.publish(&article, PublishTime::Now).await?;
			let is_out = published.state == ArticleState::Published;
			self.expect("publish", "`Published`", is_out)?;
			let has_address = published.url.is_some();
			self.expect("publish", "address", has_address)?;
			self.is_held(&published).await?;
		}
		self.checks
			.settles(
				"publish",
				|act| self.ready(act, false),
				|act| self.handle.publish(self.acted_on(act), PublishTime::Now),
				|act| {
					self.holds(act, |article| {
						article.state == ArticleState::Published
					})
				},
			)
			.await
	}

	/// An article waits until its time, which may be moved or not waited for,
	/// and one that is out is never taken back to wait.
	async fn schedules(&self) -> Result {
		let Self { checks, handle, .. } = self;
		let article = self.create(checks.next_act()).await?;
		let first = Self::later(1);
		let scheduled = checks
			.ability(
				"publish, at a time",
				handle.supports(ArticleAbility::Schedule),
				handle.publish(article.id.clone(), PublishTime::At(first)),
			)
			.await?;
		let Some(scheduled) = scheduled else {
			return OK;
		};
		// 1. at its time, then at another
		self.is_scheduled(&scheduled, first).await?;
		let moved = Self::later(2);
		let scheduled = self.publish(&article, PublishTime::At(moved)).await?;
		self.is_scheduled(&scheduled, moved).await?;
		// 2. now, without waiting
		let published = self.publish(&article, PublishTime::Now).await?;
		let is_out = published.state == ArticleState::Published;
		self.expect("publish", "`Published` before its time", is_out)?;
		// 3. it stays out, whether or not the call is refused
		let later = PublishTime::At(Self::later(1));
		handle.publish(article.id.clone(), later).await.ok();
		let held = self.held(&article.id).await?;
		let is_kept = held.state == ArticleState::Published;
		self.expect("publish", "article still out, asked to wait", is_kept)
	}

	/// An article is taken from readers and kept.
	async fn unpublishes(&self) -> Result {
		let Self { checks, handle, .. } = self;
		let mut times = vec![PublishTime::Now];
		if handle.supports(ArticleAbility::Schedule) {
			times.push(PublishTime::At(Self::later(1)));
		}
		for time in times {
			let article = self.create(checks.next_act()).await?;
			self.publish(&article, time).await?;
			for _ in 0..2 {
				let answer = handle.unpublish(article.id.clone()).await;
				let hidden = checks.ok("unpublish", answer)?;
				let is_hidden = hidden.state == ArticleState::Unpublished;
				self.expect("unpublish", "`Unpublished`", is_hidden)?;
				let is_same =
					hidden.slug == article.slug && hidden.id == article.id;
				self.expect("unpublish", "article, as it was", is_same)?;
				self.is_held(&hidden).await?;
			}
			let published = self.publish(&article, PublishTime::Now).await?;
			let is_out = published.state == ArticleState::Published;
			self.expect("publish", "`Published`, out again", is_out)?;
		}
		checks
			.settles(
				"unpublish",
				|act| self.ready(act, true),
				|act| handle.unpublish(self.acted_on(act)),
				|act| {
					self.holds(act, |article| {
						article.state == ArticleState::Unpublished
					})
				},
			)
			.await
	}

	/// An article removed is gone, and its slug free for another.
	async fn removes(&self) -> Result {
		let Self { checks, handle, .. } = self;
		let act = checks.next_act();
		let article = self.create(act).await?;
		self.publish(&article, PublishTime::Now).await?;
		checks.ok("remove", handle.remove(article.id.clone()).await)?;
		let held = handle.get(article.id.clone()).await;
		let is_gone = checks.ok("get", held)?.is_none();
		self.expect("get", "`None` for one removed", is_gone)?;
		let is_gone = self.count(article.slug.clone()).await? == 0;
		self.expect("list", "absence of one removed", is_gone)?;
		let next = self.create(act).await?;
		let is_another = next.id != article.id && next.slug == article.slug;
		self.expect("create", "slug one removed had", is_another)?;
		checks
			.settles(
				"remove",
				|act| self.ready(act, false),
				|act| handle.remove(self.acted_on(act)),
				|act| {
					let count = self.count(Self::slug(act));
					Box::pin(async move { (count.await? == 0).xok() })
				},
			)
			.await
	}

	// ---- what the checks are made of ----

	fn slug(act: usize) -> SmolStr { format!("conformance-{act}").into() }

	/// This many days from now, in whole seconds, the least a vendor keeps.
	fn later(days: u64) -> Timestamp {
		Timestamp::from_secs(Timestamp::now().secs())
			+ Duration::from_secs(days * 24 * 60 * 60)
	}

	/// An article of what every site takes.
	fn article(&self, slug: SmolStr) -> Article {
		Article {
			slug,
			meta: DocMeta {
				title: Some("Conformance".into()),
				..default()
			},
			body_html: "<p>The garden is <b>open</b></p>".into(),
			cover: None,
		}
	}

	/// The first article of each state.
	fn one_of_each(&self) -> Vec<ArticleEntry> {
		let mut found = Vec::<ArticleEntry>::new();
		for article in &self.ids.articles {
			let is_new = found.iter().all(|other| {
				core::mem::discriminant(&other.state)
					!= core::mem::discriminant(&article.state)
			});
			if is_new {
				found.push(article.clone());
			}
		}
		found
	}

	async fn create(&self, act: usize) -> Result<ArticleEntry> {
		let slug = Self::slug(act);
		let created = self
			.handle
			.create(self.article(slug.clone()), CallToken::mint())
			.await;
		let created = self.checks.ok("create", created)?;
		self.expect("create", "slug", created.slug == slug)?;
		self.expect("create", "title", created.title == "Conformance")?;
		created.xok()
	}

	async fn publish(
		&self,
		article: &ArticleEntry,
		time: PublishTime,
	) -> Result<ArticleEntry> {
		let answer = self.handle.publish(article.id.clone(), time).await;
		self.checks.ok("publish", answer)
	}

	/// Create the article of this act, and put it out where `is_out`.
	fn ready(&self, act: usize, is_out: bool) -> Reply {
		let (handle, acted_on) = (self.handle.clone(), self.acted_on.clone());
		let article = self.article(Self::slug(act));
		Box::pin(async move {
			let created = handle.create(article, CallToken::mint()).await?;
			if is_out {
				handle.publish(created.id.clone(), PublishTime::Now).await?;
			}
			acted_on
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.insert(act, created.id);
			OK
		})
	}

	/// The article this act was made [`ready`](Self::ready) with.
	fn acted_on(&self, act: usize) -> ArticleId {
		self.acted_on
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.get(&act)
			.cloned()
			.expect("an act is made ready before it is asked for")
	}

	/// Whether the article of this act is as `func` has it.
	fn holds(
		&self,
		act: usize,
		func: fn(&ArticleEntry) -> bool,
	) -> Reply<bool> {
		let held = self.handle.get(self.acted_on(act));
		Box::pin(
			async move { held.await?.is_some_and(|held| func(&held)).xok() },
		)
	}

	/// How many articles are at `slug`.
	fn count(&self, slug: SmolStr) -> Reply<usize> {
		let handle = self.handle.clone();
		Box::pin(async move {
			let (mut count, mut page) = (0, None);
			loop {
				let listed = handle.list(page).await?;
				count += listed
					.items
					.iter()
					.filter(|article| article.slug == slug)
					.count();
				match listed.next {
					Some(next) => page = Some(next),
					None => return count.xok(),
				}
			}
		})
	}

	async fn held(&self, id: &ArticleId) -> Result<ArticleEntry> {
		let held = self.checks.ok("get", self.handle.get(id.clone()).await)?;
		held.ok_or_else(|| bevyhow!("`get` lost the article `{id}`"))
	}

	/// `answered` is what a read answers too.
	async fn is_held(&self, answered: &ArticleEntry) -> Result {
		let held = self.held(&answered.id).await?;
		match held == *answered {
			true => OK,
			false => {
				bevybail!("an act answered {answered:?}, and `get` {held:?}")
			}
		}
	}

	async fn is_scheduled(
		&self,
		answered: &ArticleEntry,
		time: Timestamp,
	) -> Result {
		if answered.state != ArticleState::Scheduled(time) {
			bevybail!(
				"`publish` at {} answered {:?}",
				time.format_iso8601(),
				answered.state
			);
		}
		self.is_held(answered).await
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
	use super::super::accounting_suite::test::*;
	use super::*;
	use serde_json::json;
	use std::sync::atomic::AtomicUsize;
	use std::sync::atomic::Ordering;

	// ---- the adapter ----

	/// Its blog, which keeps no cover.
	#[derive(Debug, Clone, Component, Reflect)]
	#[reflect(Component)]
	#[component(on_insert = ProductMount::on_insert::<OfficeBlog>)]
	struct OfficeBlog {
		#[entities]
		account: Entity,
		#[reflect(default)]
		flaw: BlogFlaw,
		#[reflect(default)]
		verbs: Vec<SmolStr>,
	}

	/// A mistake the suite must find.
	#[derive(Debug, Default, Clone, Copy, PartialEq, Reflect)]
	#[reflect(Default)]
	enum BlogFlaw {
		#[default]
		Absent,
		/// The vendor's default, which is to publish.
		CreatesPublished,
		/// A create is sent again whenever its reply is lost.
		Resends,
		/// The vendor makes a slug its own, and nobody is told.
		RewritesSlugs,
		/// An update sends the vendor's default state.
		HidesOnUpdate,
		/// A time is not told to the vendor.
		ForgetsTimes,
		/// One already out is taken back to wait.
		TakesBack,
	}

	impl ProductTag for OfficeBlog {
		const ID: &'static str = "office_blog";
		fn source(&self) -> ProductSource {
			ProductSource::Account(self.account)
		}
		fn verbs(&self) -> &[SmolStr] { &self.verbs }
		fn scopes() -> Vec<ScopeNeed> { Vec::new() }
		fn land(&self, mount: &mut ProductMount) -> Result {
			let api = mount.api(
				OfficeAccount::base()?,
				Audience::Account,
				StatusReader,
			)?;
			mount.contract(ArticleSite::new(OfficeArticles {
				api: OfficeApi(api),
				flaw: self.flaw,
			}))
		}
	}

	#[derive(Clone)]
	struct OfficeArticles {
		api: OfficeApi,
		flaw: BlogFlaw,
	}

	impl OfficeArticles {
		/// Write what `func` makes of an article, answering what is held.
		fn set(
			&self,
			id: ArticleId,
			func: impl 'static + Send + FnOnce(&mut ArticleEntry) -> Result,
		) -> Reply<ArticleEntry> {
			let this = self.clone();
			Box::pin(async move {
				let mut held = this
					.get(id.clone())
					.await?
					.ok_or_else(|| bevyhow!("there is no article `{id}`"))?;
				func(&mut held)?;
				let request =
					Request::post("set").with_json_body(&json!(held))?;
				let set = this.api.0.send("set", request, Resend::Safe).await?;
				match set.json::<ArticleEntry>() {
					Ok(set) => set.xok(),
					// it was written, so what it is now is read
					Err(_) => this
						.get(id)
						.await?
						.ok_or_else(|| bevyhow!("the article is gone")),
				}
			})
		}
	}

	impl ProductProvider for OfficeArticles {
		fn id(&self) -> &'static str { "office_blog" }
		fn describe(&self) -> String { "office blog".into() }
	}

	impl ArticleProvider for OfficeArticles {
		fn lacks(&self, ability: ArticleAbility) -> Option<&'static str> {
			(ability == ArticleAbility::Cover).then_some("it shows no cover")
		}
		fn list(&self, page: Option<PageCursor>) -> Reply<Paged<ArticleEntry>> {
			self.api.call("list", json!(page), Resend::Safe)
		}
		fn get(&self, id: ArticleId) -> Reply<Option<ArticleEntry>> {
			self.api.find("get", json!(id))
		}
		fn create(
			&self,
			article: Article,
			_: CallToken,
		) -> Reply<ArticleEntry> {
			let is_plain = article.slug.chars().all(|char| {
				char.is_ascii_lowercase()
					|| char.is_ascii_digit()
					|| char == '-'
			});
			if !is_plain && self.flaw != BlogFlaw::RewritesSlugs {
				return Box::pin(async {
					bevybail!("a slug is lowercase letters and digits")
				});
			}
			let state = match self.flaw {
				BlogFlaw::CreatesPublished => ArticleState::Published,
				_ => ArticleState::Unpublished,
			};
			self.api.call(
				"create",
				json!([article.slug, article.meta.title, state]),
				match self.flaw {
					BlogFlaw::Resends => Resend::Safe,
					_ => Resend::Once {
						look: "look in the blog",
					},
				},
			)
		}
		fn update(
			&self,
			id: ArticleId,
			article: Article,
		) -> Reply<ArticleEntry> {
			let flaw = self.flaw;
			self.set(id, move |held| {
				held.slug = article.slug;
				held.title = article.meta.title.unwrap_or_default().into();
				if flaw == BlogFlaw::HidesOnUpdate {
					held.state = ArticleState::Unpublished;
				}
				OK
			})
		}
		fn publish(
			&self,
			id: ArticleId,
			time: PublishTime,
		) -> Reply<ArticleEntry> {
			let flaw = self.flaw;
			self.set(id, move |held| {
				held.state = match time {
					PublishTime::At(time) if flaw != BlogFlaw::ForgetsTimes => {
						if held.state == ArticleState::Published
							&& flaw != BlogFlaw::TakesBack
						{
							bevybail!("it is already published");
						}
						ArticleState::Scheduled(time)
					}
					_ => ArticleState::Published,
				};
				OK
			})
		}
		fn unpublish(&self, id: ArticleId) -> Reply<ArticleEntry> {
			self.set(id, |held| {
				held.state = ArticleState::Unpublished;
				OK
			})
		}
		fn remove(&self, id: ArticleId) -> Reply {
			let api = self.api.0.clone();
			Box::pin(async move {
				let request =
					Request::post("remove").with_json_body(&json!(id))?;
				api.send("remove", request, Resend::Safe).await?;
				OK
			})
		}
		fn upload_image(
			&self,
			_: MediaBytes,
			alt_text: String,
		) -> Reply<ArticleImage> {
			self.api.call("upload", json!(alt_text), Resend::Safe)
		}
	}

	// ---- its mock ----

	/// Seven articles, three to a page.
	#[derive(Clone)]
	struct BlogMock {
		articles: Arc<Mutex<Vec<ArticleEntry>>>,
		/// The last id given, none being given twice.
		last_id: Arc<AtomicUsize>,
	}

	impl Default for BlogMock {
		fn default() -> Self {
			Self {
				articles: Arc::new(Mutex::new(Self::known())),
				last_id: Arc::new(AtomicUsize::new(100)),
			}
		}
	}

	impl BlogMock {
		fn entry(id: usize, slug: &str, state: ArticleState) -> ArticleEntry {
			ArticleEntry {
				id: ArticleId::parse(&id.to_string()).unwrap(),
				title: "Hello".into(),
				slug: slug.into(),
				url: Self::url(slug, &state),
				state,
				updated: Timestamp::from_secs(id as i64),
			}
		}

		fn url(slug: &str, state: &ArticleState) -> Option<Url> {
			(*state == ArticleState::Published).then(|| {
				Url::parse(format!("https://office.example.com/{slug}"))
					.unwrap()
			})
		}

		fn known() -> Vec<ArticleEntry> {
			(1..=7)
				.map(|index| {
					let state = match index {
						1 => ArticleState::Unpublished,
						2 => ArticleState::Scheduled(Timestamp::from_secs(9)),
						3 => ArticleState::Unknown("in review".into()),
						_ => ArticleState::Published,
					};
					Self::entry(index, &format!("hello-{index}"), state)
				})
				.collect()
		}

		fn reply(&self, action: &str, body: &[u8]) -> Result<Response> {
			let mut held =
				self.articles.lock().unwrap_or_else(PoisonError::into_inner);
			let place = |held: &Vec<ArticleEntry>, id: &ArticleId| {
				held.iter().position(|article| article.id == *id)
			};
			match action {
				"list" => Response::with_json(&OfficeReplies::page(
					held.clone(),
					serde_json::from_slice(body)?,
				)),
				"get" => match place(&held, &serde_json::from_slice(body)?) {
					Some(place) => Response::with_json(&held[place]),
					None => Response::not_found().xok(),
				},
				"create" => {
					let (slug, title, state) = serde_json::from_slice::<(
						SmolStr,
						SmolStr,
						ArticleState,
					)>(body)?;
					let id = self.last_id.fetch_add(1, Ordering::Relaxed) + 1;
					// a slug is made its own
					let slug = slug
						.to_lowercase()
						.replace(|char: char| !char.is_ascii(), "");
					let mut article = Self::entry(id, &slug, state);
					article.title = title;
					held.push(article.clone());
					Response::with_json(&article)
				}
				"set" => {
					let mut article =
						serde_json::from_slice::<ArticleEntry>(body)?;
					article.url = Self::url(&article.slug, &article.state);
					match place(&held, &article.id) {
						Some(place) => {
							held[place] = article;
							Response::with_json(&held[place])
						}
						None => Response::not_found().xok(),
					}
				}
				"remove" => {
					let id = serde_json::from_slice::<ArticleId>(body)?;
					held.retain(|article| article.id != id);
					Response::with_json(&())
				}
				"upload" => Response::with_json(&ArticleImage {
					id: "i1".into(),
					url: Url::parse("https://office.example.com/i1.png")?,
					alt_text: serde_json::from_slice(body)?,
				}),
				_ => Response::not_found().xok(),
			}
		}
	}

	impl VendorMock for BlogMock {
		fn install(&self, app: &mut App) {
			app.register_type::<OfficeAccount>()
				.register_type::<OfficeBlog>();
		}
		fn answer(
			&self,
			request: Request,
		) -> SendBoxedFuture<Result<Response>> {
			let this = self.clone();
			Box::pin(async move {
				let (parts, body) = request.into_parts();
				let body = body.into_bytes().await?;
				let action = parts.path().last().cloned().unwrap_or_default();
				this.reply(&action, &body)
			})
		}
		fn refuse(
			&self,
			_: &Request,
			refusal: MockRefusal,
		) -> Option<Response> {
			OfficeReplies::refuse(refusal)
		}
		fn happen(&self, _: MockEvent) {}
	}

	// ---- its suite ----

	async fn run(flaw: BlogFlaw) -> Result {
		let scene = format!(
			r#"
<OfficeAccount bx:ref="office" name="office"/>
<OfficeBlog account=$entity:office flaw={flaw:?} verbs=["articles"]/>
"#
		);
		MockTransport::new(BlogMock::default())
			.run(&scene, move |scene| async move {
				let site = scene.handle::<ArticleSite>().await?;
				let ids = ArticleMockIds {
					articles: BlogMock::known(),
					missing: ArticleId::parse("99")?,
					image: MediaBytes::new(MediaType::Png, vec![0x89]),
					is_keyed: false,
				};
				ArticleSite::run(site, scene.mock.clone(), ids).await
			})
			.await
	}

	async fn found(flaw: BlogFlaw) -> String {
		run(flaw).await.unwrap_err().to_string()
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn conforms() { run(BlogFlaw::Absent).await.unwrap(); }

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_draft_published() {
		found(BlogFlaw::CreatesPublished)
			.await
			.xpect_contains("`create` did not give its `Unpublished`");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_article_created_twice() {
		found(BlogFlaw::Resends).await.xpect_contains("`create`");
	}

	/// It would be created anew each time it is saved.
	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_slug_rewritten() {
		found(BlogFlaw::RewritesSlugs)
			.await
			.xpect_contains("refuse a slug the site rewrites");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_update_that_hides() {
		found(BlogFlaw::HidesOnUpdate)
			.await
			.xpect_contains("`update` made an article that was Published");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_a_time_forgotten() {
		found(BlogFlaw::ForgetsTimes)
			.await
			.xpect_contains("answered Published");
	}

	#[beet::test(timeout_ms = 30_000)]
	async fn finds_an_article_taken_back() {
		found(BlogFlaw::TakesBack)
			.await
			.xpect_contains("article still out");
	}
}
