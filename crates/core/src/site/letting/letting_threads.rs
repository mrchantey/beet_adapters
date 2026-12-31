//! [`LettingThreads`], what guests and their host write to each other.
use crate::prelude::*;
use beet::exports::bevy::input::keyboard::Key;
use beet::prelude::*;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct LettingThreads(pub LettingSite);

/// The rows of a thread, and what tells each from the others.
pub(super) struct SaidRows {
	pub rows: Vec<SiteRow>,
	pub keys: Vec<SmolStr>,
}

impl LettingThreads {
	/// What the host's side is called, which the site does not say of itself.
	const HOST: &'static str = "host";

	const SELECT_ALL: PageFunction = PageFunction::new(
		"beet-adapters/select-all",
		"function(){
		this.focus();
		if (this.select) return this.select();
		getSelection().selectAllChildren(this);
	}",
	);
	pub(super) const FUNCTIONS: [PageFunction; 1] = [Self::SELECT_ALL];

	/// How long the site says it would not send a text before that is taken for
	/// what became of it, since it may say as much of a part it left out.
	const REFUSED: Duration = Duration::from_secs(2);

	/// The rows of a thread, read from the newest back.
	fn messages(&self) -> SiteList {
		let page = &self.0.pages.thread;
		SiteList {
			rows: page.messages.clone(),
			keys: Arc::new(Self::keys),
			// a thread begins with something
			none: None,
			more: page.more.clone(),
			from_end: true,
		}
	}

	/// What tells each of a thread's rows from the others: the site's own id,
	/// else a digest of who said it, when and what, which is the same however
	/// much of the thread is shown.
	fn keys(rows: &[SiteRow]) -> Vec<SmolStr> {
		rows.iter()
			.map(|row| match row.get("id").filter(|id| !id.is_empty()) {
				Some(id) => id.replace('/', "~2F").into(),
				None => {
					// what follows a picture's address may change each time
					let files = row
						.all("file")
						.iter()
						.filter_map(|file| file.split(['?', '#']).next());
					let said = ["author", "time", "text"]
						.map(|name| row.text(name))
						.into_iter()
						.chain(files)
						.collect::<Vec<_>>()
						.join("\u{1f}");
					let digest = digest_ext::stable_u64(said.as_bytes());
					format!("{digest:016x}").into()
				}
			})
			.collect()
	}

	/// The site's own id for the thread, and its address.
	fn url(&self, thread: &VendorThreadId) -> Result<(SmolStr, Url)> {
		let path = &self.0.pages.thread.path;
		match thread.parts().as_slice() {
			[id] => (id.clone(), path.url(&self.0.home, id)).xok(),
			_ => bevybail!("`{thread}` is no thread of {}", self.id()),
		}
	}

	/// The rows before `before`, the newest there are for none.
	pub async fn read(
		&self,
		thread: &VendorThreadId,
		before: Option<SmolStr>,
	) -> Result<SaidRows> {
		let (site, list) = (&self.0.site, self.messages());
		let (id, url) = self.url(thread)?;
		let path = &self.0.pages.thread.path;
		let work = async |page: Page| {
			let rows = site.rows_past(&page, &list, before.as_deref()).await?;
			// last, since a page may become another's as it is read
			self.0.check_address(&page, path, &id).await?;
			rows.xok()
		};
		let rows = match &before {
			Some(_) => site.with_page(url, work).await,
			None => site.with_fresh_page(url, work).await,
		}?;
		SaidRows {
			keys: Self::keys(&rows),
			rows,
		}
		.xok()
	}

	/// What `row` holds, `None` for what nobody said or what never went.
	pub fn post(
		&self,
		thread: &VendorThreadId,
		key: &str,
		row: &SiteRow,
	) -> Result<Option<VendorPost>> {
		if row.has("notice") || row.has("unsent") {
			return None.xok();
		}
		let page = &self.0.pages.thread;
		let changed = |field: &str| {
			self.0
				.site
				.changed(format!("{field} of each {}", page.messages.name))
		};
		let is_sent = match (row.has("sent"), row.has("received")) {
			(true, false) => true,
			(false, true) => false,
			_ => return Err(changed("side")),
		};
		let author = match (is_sent, row.text("author")) {
			(true, _) => self.host()?,
			(false, "") => return Err(changed("author")),
			(false, name) => {
				// a name alone is nobody's in particular but here
				let id = match row.text("author_id") {
					"" => format!("{thread}.{name}"),
					id => id.to_string(),
				};
				let id = VendorActor::id(self.id(), &id)?;
				ThreadActor::new_with_id(id, name, ThreadActorKind::User)
			}
		};
		VendorPost {
			id: VendorPostId::parse(key)?,
			author,
			text: PostMarkup::plain(row.text("text")).to_markdown(),
			files: row.all("file").iter().map(Self::file).collect(),
			sent: (page.time)(row.text("time"))
				.ok_or_else(|| changed("time"))?,
			reply_to: None,
			thread: None,
		}
		.xsome()
		.xok()
	}

	fn host(&self) -> Result<ThreadActor> {
		ThreadActor::new_with_id(
			VendorActor::id(self.id(), Self::HOST)?,
			"Host",
			ThreadActorKind::Agent,
		)
		.xok()
	}

	fn file(url: &SmolStr) -> VendorFile {
		let url = Url::coerce(url);
		VendorFile {
			name: url.last_segment().map(SmolStr::new),
			media_type: url
				.file_extension()
				.map(|extension| MediaType::from_extension(extension)),
			reference: url.to_string().into(),
			size: None,
		}
	}

	/// `posts` as the one message they are.
	fn write(&self, posts: Vec<IntoPost>) -> Result<String> {
		let mut parts = Vec::new();
		for post in posts {
			match post {
				IntoPost::Text(text) => parts
					.push(PostMarkup::parse(&text).to_plain().trim().into()),
				IntoPost::Url { url, .. } => parts.push(url.to_string()),
				_ => bevybail!("{} is sent a text and no file", self.id()),
			}
		}
		let text = Self::typeable(&parts.join("\n\n"));
		if text.is_empty() {
			bevybail!("there is nothing to send");
		}
		let limit = self.text_limit();
		match limit.exceeded_by(&text) {
			Some(found) => {
				Err(VendorThreadError::TooLong { limit, found }.into())
			}
			None => text.xok(),
		}
	}

	/// Type `text` on the `page` of the thread the site calls `id` and send it,
	/// answering the row that then shows.
	async fn send_on(
		&self,
		page: Page,
		id: SmolStr,
		text: String,
	) -> Result<SmolStr> {
		const ACTION: &str = "vendor-threads/send";
		let site = &self.0.site;
		let names = &self.0.pages.thread;
		// 1. what is there already, and a box nobody is writing in
		let before = site.find_rows(&page, &names.messages, None).await?;
		let before = Self::keys(&before);
		let composer = site.find(&page, &names.composer).await?;
		if !SitePages::typed(&composer).await?.trim().is_empty() {
			return Err(site.failure(
				ACTION,
				ApiFailureKind::Conflict,
				"somebody is writing there, which this would send with it",
			));
		}
		self.0.check_address(&page, &names.path, &id).await?;
		// 2. typed, and all of it there before anything is pressed
		let words = Self::words(&text);
		let mut above = String::new();
		let typed = self.write_in(&composer, &text, &mut above).await;
		if !matches!(typed, Ok(true)) {
			// a box may send what it holds as a line of it is begun
			if !above.is_empty()
				&& self.may_have_gone(&page, &composer, &before, &above).await
			{
				// what is left there would be taken for somebody writing
				Self::clear(&composer).await.ok();
				let err =
					bevyhow!("a part of it may have gone as it was typed");
				return Err(site.unknown(ACTION, err));
			}
			Self::clear(&composer).await?;
			typed?;
			return Err(match page.supports(PageAbility::TrustedInput) {
				true => site.changed(names.composer.name),
				false => BrowserError::Unsupported {
					provider: page.describe().into(),
					ability: PageAbility::TrustedInput,
				}
				.into(),
			});
		}
		let ready = async {
			let send = site.find(&page, &names.send).await?;
			// one there all along says nothing of this text
			let is_refusing = site.shows(&page, &names.refusal).await?;
			self.0.check_address(&page, &names.path, &id).await?;
			(send, is_refusing).xok()
		};
		let (send, is_refusing) = match ready.await {
			Ok(ready) => ready,
			Err(err) => {
				Self::clear(&composer).await?;
				return Err(err);
			}
		};
		// 3. sent, and from here nothing proves it was not
		let sent = async {
			send.click().await?;
			self.appeared(&page, &before, &words, is_refusing).await
		}
		.await
		.map_err(|err| site.unknown(ACTION, err))?;
		match sent {
			SentRow::Shown(key) => key.xok(),
			SentRow::Refused => {
				// what is left there would be taken for somebody writing
				Self::clear(&composer).await.ok();
				Err(site.failure(
					ACTION,
					ApiFailureKind::Forbidden,
					"the site would not send it, as it does with contact \
					 details and links",
				))
			}
		}
	}

	/// Whether the lines `above` the one being typed may have been sent: they
	/// left the `composer`, or something of the host's came to show past
	/// `before`.
	async fn may_have_gone(
		&self,
		page: &Page,
		composer: &WebElement,
		before: &[SmolStr],
		above: &str,
	) -> bool {
		let is_held = SitePages::typed(composer).await.is_ok_and(|typed| {
			Self::words(&typed)
				.strip_prefix(above)
				.is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
		});
		if !is_held {
			return true;
		}
		let start = Instant::now();
		loop {
			let is_last = start.elapsed() >= Self::REFUSED;
			let names = &self.0.pages.thread.messages;
			match self.0.site.read_rows(page, names).await {
				Ok(rows) if !Self::sent_since(&rows, before).is_empty() => {
					return true;
				}
				Ok(_) if is_last => return false,
				Err(err) if is_last || !BrowserError::is_stale(&err) => {
					return true;
				}
				_ => {}
			}
			time_ext::sleep(poll_ext::DEFAULT_INTERVAL).await;
		}
	}

	/// What the host's side sent after the last row of `before`, by its key,
	/// one still on its way too. One above that is older, and only now shown.
	fn sent_since<'a>(
		rows: &'a [SiteRow],
		before: &[SmolStr],
	) -> Vec<(&'a SiteRow, SmolStr)> {
		let keys = Self::keys(rows);
		let last = keys.iter().rposition(|key| before.contains(key));
		if last.is_none() && !before.is_empty() {
			return Vec::new();
		}
		rows.iter()
			.zip(keys)
			.skip(last.map_or(0, |last| last + 1))
			.filter(|(row, _)| row.has("sent") && !row.has("notice"))
			.collect()
	}

	/// The row that shows once a text is sent, one the site altered only where
	/// it left the box and most of what the row holds is of it.
	async fn appeared(
		&self,
		page: &Page,
		before: &[SmolStr],
		words: &str,
		is_refusing: bool,
	) -> Result<SentRow> {
		let site = &self.0.site;
		let names = &self.0.pages.thread;
		let start = Instant::now();
		let mut refused = None::<Instant>;
		loop {
			let is_last = start.elapsed() >= page.timeout();
			let looked = async {
				let rows = site.read_rows(page, &names.messages).await?;
				(rows, site.shows(page, &names.refusal).await?).xok()
			};
			let (rows, shows_refusal) = match looked.await {
				Ok(looked) => looked,
				// a site may load its page again once it sent
				Err(err) if BrowserError::is_stale(&err) => default(),
				Err(err) => return Err(err),
			};
			// one on its way may yet be sent, whatever else the site says
			let new = Self::sent_since(&rows, before);
			let is_sent = |row: &SiteRow| !row.has("unsent");
			let same = new.iter().find(|(row, _)| {
				is_sent(row) && Self::words(row.text("text")) == words
			});
			if let Some((_, key)) = same {
				return SentRow::Shown(key.clone()).xok();
			}
			if !is_refusing && shows_refusal {
				let since = *refused.get_or_insert_with(Instant::now);
				if new.is_empty()
					&& (is_last || since.elapsed() >= Self::REFUSED)
				{
					return SentRow::Refused.xok();
				}
			}
			if is_last {
				if let [(row, key)] = new.as_slice()
					&& is_sent(row) && Self::is_altered(row.text("text"), words)
					&& self.is_written(page).await?
				{
					warn!("{} altered what was sent", self.id());
					return SentRow::Shown(key.clone()).xok();
				}
				bevybail!("it did not show in the thread");
			}
			time_ext::sleep(poll_ext::DEFAULT_INTERVAL).await;
		}
	}

	/// Whether `shown` may be what the site made of `words`, most of it being
	/// theirs, rather than something else the host sent meanwhile.
	fn is_altered(shown: &str, words: &str) -> bool {
		let words = words.split(' ').collect::<Vec<_>>();
		let shown = shown.split_whitespace().collect::<Vec<_>>();
		let kept = shown.iter().filter(|word| words.contains(word)).count();
		kept * 2 > shown.len()
	}

	/// Whether the box was emptied.
	async fn is_written(&self, page: &Page) -> Result<bool> {
		let names = &self.0.pages.thread;
		let composer = self.0.site.find(page, &names.composer).await?;
		SitePages::typed(&composer).await?.trim().is_empty().xok()
	}

	/// Type `text`, a line begun with shift held, since enter alone sends in
	/// many a box. Whether the box holds all of it, looked at after each line
	/// and each one begun so that nothing follows a part that went, `above`
	/// being the words above the line it came to.
	async fn write_in(
		&self,
		composer: &WebElement,
		text: &str,
		above: &mut String,
	) -> Result<bool> {
		composer.click().await?;
		let provider = composer.page().provider();
		let holds = async |words: &str| -> Result<bool> {
			let typed = SitePages::typed(composer).await?;
			(Self::words(&typed) == words).xok()
		};
		let mut written = String::new();
		for (index, line) in text.lines().enumerate() {
			if index > 0 {
				*above = Self::words(&written);
				let mut begin = vec![InputAction::PressKey(Key::Shift)];
				begin.extend(InputAction::tap(Key::Enter));
				begin.push(InputAction::ReleaseKey(Key::Shift));
				provider.input(begin).await?;
				if !holds(above).await? {
					return false.xok();
				}
				written.push('\n');
			}
			provider.input(InputAction::text(line).collect()).await?;
			written.push_str(line);
			if !holds(&Self::words(&written)).await? {
				return false.xok();
			}
		}
		true.xok()
	}

	/// `text` as keys may type it: a tab, which would leave the box, is a space,
	/// each way to end a line one line's end, and what shows as nothing or is a
	/// key of WebDriver's own is left out.
	fn typeable(text: &str) -> String {
		text.replace("\r\n", "\n")
			.chars()
			.filter_map(|char| match char {
				'\t' => Some(' '),
				'\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}'
				| '\u{2029}' => Some('\n'),
				'\u{200b}' | '\u{feff}' | '\u{e000}'..='\u{e05f}' => None,
				char if char.is_control() => None,
				char => Some(char),
			})
			.collect::<String>()
			.trim()
			.to_string()
	}

	async fn clear(composer: &WebElement) -> Result {
		let realm = SitePages::realm(composer.page());
		composer.call(realm, Self::SELECT_ALL, default()).await?;
		composer.press(Key::Delete).await
	}

	/// The words of a text, however it is spaced.
	fn words(text: &str) -> String {
		text.split_whitespace().collect::<Vec<_>>().join(" ")
	}
}

/// What became of a text once its button was pressed.
enum SentRow {
	/// It shows, by this key.
	Shown(SmolStr),
	/// The site says that it would not.
	Refused,
}

impl ProductProvider for LettingThreads {
	fn id(&self) -> &'static str { self.0.site.product() }
	fn describe(&self) -> String { self.0.describe() }
}

impl VendorThreadProvider for LettingThreads {
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
		match ability {
			VendorThreadAbility::List
			| VendorThreadAbility::History
			| VendorThreadAbility::OlderHistory
			| VendorThreadAbility::MarkRead => None,
			VendorThreadAbility::Actors => Some(
				"a thread is read for who wrote in it, and a list of who may has \
				 not been looked for",
			),
			VendorThreadAbility::Open => Some(
				"a guest is taken to write first, a page to begin a thread on \
				 having not been looked for",
			),
			VendorThreadAbility::ReplyTo => {
				Some("a way to quote a message has not been looked for")
			}
			VendorThreadAbility::SendFiles => {
				Some("a way to add a picture has not been looked for")
			}
			VendorThreadAbility::Revise => {
				Some("a way to change a message has not been looked for")
			}
			VendorThreadAbility::TellsRevisions => {
				Some("the inbox is watched for what is new, and tells no edit")
			}
			VendorThreadAbility::ShowTyping => {
				Some("a text is typed as it is sent, and not before")
			}
			VendorThreadAbility::Keyed => {
				Some("a press of the button sends, whatever was sent before it")
			}
		}
	}

	fn text_limit(&self) -> TextLimit { self.0.pages.thread.limit }

	fn me(&self) -> Reply<ThreadActor> {
		let host = self.host();
		Box::pin(async move { host })
	}

	fn send(
		&self,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		_reply_to: Option<VendorPostId>,
		_token: CallToken,
	) -> Reply<Vec<VendorPostId>> {
		let this = self.clone();
		Box::pin(async move {
			let text = this.write(posts)?;
			let (id, url) = this.url(&thread)?;
			let key = this
				.0
				.site
				.with_fresh_page(url, |page| this.send_on(page, id, text))
				.await?;
			vec![VendorPostId::parse(&key)?].xok()
		})
	}

	fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
		let this = self.clone();
		Box::pin(async move {
			let url = this.0.home.join(Url::coerce(file.reference.as_str()));
			// a reference is whatever a caller says it is, so none but the
			// hosts there are is asked
			let is_at = |host: &Url| {
				host.scheme() == url.scheme()
					&& host.authority() == url.authority()
			};
			let Some((_, files)) =
				this.0.files.iter().find(|(host, _)| is_at(host))
			else {
				bevybail!("`{}` is no file of {}", file.reference, this.id());
			};
			let response = files
				.send(
					"vendor-threads/file",
					// which could lead to a host that is none of those
					Request::get(url.path_and_query())
						.with_redirects(Redirects::None),
					Resend::Safe,
				)
				.await?;
			let media_type = response
				.headers
				.first_raw("content-type")
				.map(MediaType::from)
				.or(file.media_type)
				.unwrap_or(MediaType::Bytes);
			MediaBytes::new(media_type, response.body).xok()
		})
	}

	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let this = self.clone();
		Box::pin(async move {
			let after = page.as_ref().map(PageCursor::as_str);
			let rows = this.0.inbox(after, Duration::ZERO).await?;
			let next = rows.last().map(|(id, _)| PageCursor::new(id.clone()));
			let items = rows
				.into_iter()
				.map(|(id, row)| {
					VendorThread {
						id: VendorThreadId::from_parts(&[&id])?,
						name: row.get("guest").map(SmolStr::new),
						kind: VendorThreadKind::Direct,
					}
					.xok()
				})
				.collect::<Result<Vec<_>>>()?;
			Paged { items, next }.xok()
		})
	}

	fn history(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<VendorPost>> {
		let this = self.clone();
		Box::pin(async move {
			let before = page.map(|page| SmolStr::new(page.as_str()));
			let SaidRows { rows, keys } = this.read(&thread, before).await?;
			let mut items = Vec::new();
			for (row, key) in rows.iter().zip(&keys) {
				items.extend(this.post(&thread, key, row)?);
			}
			Paged {
				items,
				next: keys.first().cloned().map(PageCursor::new),
			}
			.xok()
		})
	}

	fn mark_read(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			// a thread opened is a thread read
			let mut read = this.read(&thread, None).await?;
			while !read.keys.iter().any(|key| key == post.as_str()) {
				let Some(before) = read.keys.first().cloned() else {
					return Err(this.0.site.failure(
						"vendor-threads/mark-read",
						ApiFailureKind::NotFound,
						"the thread holds no such post",
					));
				};
				read = this.read(&thread, Some(before)).await?;
			}
			OK
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn row(held: &[(&str, &str)]) -> SiteRow {
		let held = held
			.iter()
			.map(|(name, text)| (name.to_string(), vec![text.to_string()]))
			.collect::<HashMap<_, _>>();
		serde_json::from_value(serde_json::to_value(held).unwrap()).unwrap()
	}

	/// A site that gives a message no id has it told the same each time,
	/// whatever else is shown and however its picture is signed.
	#[beet::test]
	fn keys_a_row_by_what_was_said() {
		let said = |time: &str, file: &str| {
			row(&[("author", "Mira"), ("time", time), ("file", file)])
		};
		let keys = LettingThreads::keys(&[
			said("2026-12-24T10:00:00Z", "/a.png?key=1"),
			said("2026-12-24T10:01:00Z", "/a.png?key=2"),
		]);
		keys[0].xref().xpect_not_eq(keys[1].clone());
		LettingThreads::keys(&[said("2026-12-24T10:01:00Z", "/a.png?key=3")])
			.xpect_eq(vec![keys[1].clone()]);
	}

	/// An older row only now shown is not what was just sent.
	#[beet::test]
	fn takes_nothing_older_for_what_was_sent() {
		let sent = |id: &str| row(&[("id", id), ("sent", "")]);
		let before = ["2".into(), "3".into()];
		let ids = |rows: &[SiteRow]| {
			LettingThreads::sent_since(rows, &before)
				.into_iter()
				.map(|(_, key)| key.to_string())
				.collect::<Vec<_>>()
		};
		ids(&[sent("1"), sent("2"), sent("3")]).xpect_empty();
		ids(&[sent("1"), sent("3"), sent("4")]).xpect_eq(vec!["4".to_string()]);
		// nothing says where these are
		ids(&[sent("8"), sent("9")]).xpect_empty();
	}

	/// No key of a text leaves the box it is typed in, or sends it.
	#[beet::test]
	fn types_no_other_key() {
		LettingThreads::typeable("a\tb\r\nc\rd\u{2028}e\u{200b}f\u{7}\u{e007}")
			.xpect_eq("a b\nc\nd\nef".to_string());
		// one that joins the parts of a picture is not left out
		let family = "\u{1f468}\u{200d}\u{1f467}";
		LettingThreads::typeable(family).xpect_eq(family.to_string());
	}

	#[beet::test]
	fn knows_what_a_site_altered() {
		let words = "Call 0400 000 000 on the day";
		LettingThreads::is_altered("Call (hidden) on the day", words)
			.xpect_true();
		LettingThreads::is_altered("On my way", words).xpect_false();
		LettingThreads::is_altered("", words).xpect_false();
	}
}
