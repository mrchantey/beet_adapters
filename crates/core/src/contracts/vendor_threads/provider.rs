//! What a product writes to be a vendor's threads, and the handle over it.
use crate::prelude::*;
use beet::prelude::*;

/// The threads of one account at a vendor, ie a Slack workspace, a Telegram
/// bot or a property's guests.
pub trait VendorThreadProvider: ProductProvider {
	/// What was tried for an ability the product has not got.
	fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str>;
	/// Counted after conversion, by the provider.
	fn text_limit(&self) -> TextLimit;
	/// The account as the others in a thread see it, of kind `Agent`. Asked
	/// once.
	fn me(&self) -> Reply<Actor>;
	/// Send, answering once accepted, which may be before delivery.
	///
	/// A text, a url or a file, any other kind refused. A text is Markdown,
	/// turned into the vendor's markup or plain text by [`PostMarkup`], an
	/// image is sent as one and any other file as a document. Every id where
	/// the vendor makes several of it, a text past what a caption holds going
	/// first as its own.
	fn send(
		&self,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		reply_to: Option<VendorPostId>,
		token: CallToken,
	) -> Reply<Vec<VendorPostId>>;
	fn read_file(&self, file: VendorFile) -> Reply<MediaBytes>;

	// ---- by ability ----

	/// The threads the account is in, subthreads left out.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<VendorThread>> {
		let _ = page;
		Unsupported::reply(self, VendorThreadAbility::List)
	}
	/// The newest page first, each page in the order it was said.
	fn history(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<VendorPost>> {
		let _ = (thread, page);
		Unsupported::reply(self, VendorThreadAbility::History)
	}
	fn actors(
		&self,
		thread: VendorThreadId,
		page: Option<PageCursor>,
	) -> Reply<Paged<Actor>> {
		let _ = (thread, page);
		Unsupported::reply(self, VendorThreadAbility::Actors)
	}
	/// The direct thread with someone, created if there is none.
	fn open(&self, actor: ActorId) -> Reply<VendorThread> {
		let _ = actor;
		Unsupported::reply(self, VendorThreadAbility::Open)
	}
	/// Replace the text of a post the account sent.
	fn edit(
		&self,
		thread: VendorThreadId,
		post: VendorPostId,
		text: String,
	) -> Reply {
		let _ = (thread, post, text);
		Unsupported::reply(self, VendorThreadAbility::Revise)
	}
	fn delete(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let _ = (thread, post);
		Unsupported::reply(self, VendorThreadAbility::Revise)
	}
	/// Read up to and including `post`.
	fn mark_read(&self, thread: VendorThreadId, post: VendorPostId) -> Reply {
		let _ = (thread, post);
		Unsupported::reply(self, VendorThreadAbility::MarkRead)
	}
	/// Show the account as typing, for as long as the vendor shows it.
	fn show_typing(&self, thread: VendorThreadId) -> Reply {
		let _ = thread;
		Unsupported::reply(self, VendorThreadAbility::ShowTyping)
	}
}

/// What some vendors' threads can do and others cannot.
#[derive(
	Debug, Clone, Copy, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize,
)]
pub enum VendorThreadAbility {
	List,
	/// At least its newest page.
	History,
	/// History pages back past the newest few posts.
	OlderHistory,
	Actors,
	Open,
	ReplyTo,
	SendFiles,
	/// `edit` and `delete`.
	Revise,
	/// Tells of an edit or a deletion made by somebody else.
	TellsRevisions,
	MarkRead,
	ShowTyping,
	/// The vendor itself honors the token of a send.
	Keyed,
}

contract_handle! {
	/// A vendor's threads, landed by its product, ie `<Slack/>`.
	pub struct VendorThreads(VendorThreadProvider, VendorThreadAbility);

	fn me() -> Actor;
	fn read_file(file: VendorFile) -> MediaBytes;
	fn list(page: Option<PageCursor>) -> Paged<VendorThread>, needs List;
	fn history(thread: VendorThreadId, page: Option<PageCursor>) -> Paged<VendorPost>, needs History;
	fn actors(thread: VendorThreadId, page: Option<PageCursor>) -> Paged<Actor>, needs Actors;
	fn open(actor: ActorId) -> VendorThread, needs Open;
	fn edit(thread: VendorThreadId, post: VendorPostId, text: String) -> (), needs Revise;
	fn delete(thread: VendorThreadId, post: VendorPostId) -> (), needs Revise;
	fn mark_read(thread: VendorThreadId, post: VendorPostId) -> (), needs MarkRead;
	fn show_typing(thread: VendorThreadId) -> (), needs ShowTyping;
}

impl VendorThreads {
	/// [`VendorThreadProvider::text_limit`]
	pub fn text_limit(&self) -> TextLimit { self.provider.text_limit() }

	/// [`VendorThreadProvider::send`], once for each token.
	pub fn send(
		&self,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		reply_to: Option<VendorPostId>,
		token: CallToken,
	) -> Reply<Vec<VendorPostId>> {
		if let Err(err) = self.check_send(&posts, reply_to.as_ref()) {
			return Box::pin(async move { Err(err) });
		}
		let arguments = Self::send_arguments(&thread, &posts, &reply_to);
		let provider = self.provider.clone();
		CallReceipts::once(
			self.receipts.as_ref(),
			"vendor-threads/send",
			token,
			arguments,
			move |token| provider.send(thread, posts, reply_to, token),
			|sent| sent.iter().map(|id| id.as_str().into()).collect(),
			|sent| {
				Box::pin(async move {
					sent.iter().map(|id| VendorPostId::parse(id)).collect()
				})
			},
		)
	}

	/// One send, or several where a text is past the limit, measured on the
	/// Markdown: split between paragraphs, else at a line, then a word, a code
	/// block closed and opened again.
	///
	/// Each part goes under `token.part(index)`,
	/// [`PartlySent`](VendorThreadError::PartlySent) where one of them fails
	/// after another went. The first part carries `reply_to` and the last the
	/// files.
	pub async fn send_split(
		&self,
		thread: VendorThreadId,
		posts: Vec<IntoPost>,
		reply_to: Option<VendorPostId>,
		token: CallToken,
	) -> Result<Vec<VendorPostId>> {
		let sends = Self::split(posts, &self.text_limit());
		if sends.len() == 1 {
			let posts = sends.into_iter().next().unwrap_or_default();
			return self.send(thread, posts, reply_to, token).await;
		}
		let mut sent = Vec::new();
		for (index, posts) in sends.into_iter().enumerate() {
			let reply_to = reply_to.clone().filter(|_| index == 0);
			match self
				.send(thread.clone(), posts, reply_to, token.part(index))
				.await
			{
				Ok(ids) => sent.extend(ids),
				Err(err) if sent.is_empty() => return Err(err),
				Err(err) => {
					warn!("a part of a send to {self:?} failed: {err}");
					return Err(
						VendorThreadError::partly_sent(sent, &err).into()
					);
				}
			}
		}
		sent.xok()
	}

	/// Refuse what the product cannot send before it is asked.
	fn check_send(
		&self,
		posts: &[IntoPost],
		reply_to: Option<&VendorPostId>,
	) -> Result {
		if posts.is_empty() {
			bevybail!("there is nothing to send");
		}
		if reply_to.is_some() {
			self.require(VendorThreadAbility::ReplyTo)?;
		}
		for post in posts {
			match post {
				IntoPost::Text(_) | IntoPost::Url { .. } => {}
				IntoPost::Bytes { .. } => {
					self.require(VendorThreadAbility::SendFiles)?
				}
				_ => bevybail!(
					"a vendor is sent a text, a url or a file, never a tool \
					 call or its output"
				),
			}
		}
		Ok(())
	}

	/// What a receipt is a digest of, a file by its content id.
	fn send_arguments(
		thread: &VendorThreadId,
		posts: &[IntoPost],
		reply_to: &Option<VendorPostId>,
	) -> serde_json::Value {
		let posts = posts
			.iter()
			.map(|post| match post {
				IntoPost::Text(text) => serde_json::json!({ "text": text }),
				IntoPost::Url { url, .. } => serde_json::json!({ "url": url }),
				IntoPost::Bytes {
					bytes, file_stem, ..
				} => serde_json::json!({
					"cid": Cid::new(Cid::RAW, bytes).to_string(),
					"file_stem": file_stem,
				}),
				_ => serde_json::Value::Null,
			})
			.collect::<Vec<_>>();
		serde_json::json!({
			"thread": thread.as_str(),
			"posts": posts,
			"reply_to": reply_to.as_ref().map(VendorPostId::as_str),
		})
	}

	/// The sends `posts` make within `limit`: a text too long is several, each
	/// its own send, and what is not text goes with the last of them.
	fn split(posts: Vec<IntoPost>, limit: &TextLimit) -> Vec<Vec<IntoPost>> {
		let mut sends = vec![Vec::new()];
		for post in posts {
			let IntoPost::Text(text) = post else {
				sends.last_mut().expect("starts with one").push(post);
				continue;
			};
			let mut parts = MarkdownSplit::new(limit).split(&text).into_iter();
			if let Some(first) = parts.next() {
				sends
					.last_mut()
					.expect("starts with one")
					.push(IntoPost::Text(first));
			}
			sends.extend(parts.map(|part| vec![IntoPost::Text(part)]));
		}
		sends
	}
}

impl Contract for VendorThreads {
	const PREFIX: &'static str = "vendor-threads";
	fn verbs() -> Vec<Verb> {
		vec![
			Verb::read::<VendorThreadsList>("vendor-threads/list"),
			Verb::read::<VendorThreadsHistory>(
				"vendor-threads/history/:thread",
			),
			Verb::read::<VendorThreadsActors>("vendor-threads/actors/:thread"),
			Verb::read::<VendorThreadsFile>("vendor-threads/file"),
			Verb::read::<VendorThreadsSeen>("vendor-threads/seen"),
			Verb::write::<VendorThreadsMarkRead>(
				"vendor-threads/mark-read/:thread/:post",
			),
			Verb::shared::<VendorThreadsSend>("vendor-threads/send")
				.shows(super::verbs::describe_send),
			Verb::shared::<VendorThreadsOpen>("vendor-threads/open/:actor"),
			Verb::shared::<VendorThreadsEdit>("vendor-threads/edit")
				.shows(super::verbs::describe_edit),
			Verb::shared::<VendorThreadsDelete>(
				"vendor-threads/delete/:thread/:post",
			)
			.and(VerbLabel::Permanent)
			.shows(super::verbs::describe_delete),
		]
	}
	fn provider(&self) -> &dyn ProductProvider { &*self.provider }
	fn with_receipts(mut self, receipts: CallReceipts) -> Self {
		self.receipts = Some(receipts);
		self
	}
}

/// Why a vendor's thread would not take a send.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum VendorThreadError {
	/// No free text here until the other side writes, whether the time to
	/// reply ran out or they never have.
	#[error("nothing may be sent here until the other side writes again")]
	ReplyPeriodOver,
	#[error(
		"the text is too long: {found:?}, where the vendor takes {limit:?}"
	)]
	TooLong { limit: TextLimit, found: TextLength },
	#[error("the file is {found} bytes, where the vendor takes {limit}")]
	FileTooLarge { limit: usize, found: usize },
	/// It goes on under another id, which nothing follows by itself.
	#[error("this thread goes on as `{to}`")]
	Moved { to: VendorThreadId },
	/// These went and the rest did not, but for the next of them where it is
	/// `next_unknown`.
	#[error(
		"only the first {} parts were sent{}",
		sent.len(),
		match next_unknown {
			true => ", and whether the next one was is not known",
			false => "",
		}
	)]
	PartlySent {
		sent: Vec<VendorPostId>,
		next_unknown: bool,
	},
}

impl VendorThreadError {
	/// These went, and the next ended in `err`, which may not say whether it
	/// did.
	pub fn partly_sent(sent: Vec<VendorPostId>, err: &BevyError) -> Self {
		Self::PartlySent {
			sent,
			next_unknown: CallReceipt::is_unsettled_by(err),
		}
	}
}

/// Splits Markdown so that each part is within a limit.
struct MarkdownSplit<'a> {
	limit: &'a TextLimit,
}

impl<'a> MarkdownSplit<'a> {
	/// What closes and opens a code block, and what is kept free to close one.
	const FENCE: &'static str = "```";

	fn new(limit: &'a TextLimit) -> Self { Self { limit } }

	fn fits(&self, text: &str) -> bool {
		self.limit.exceeded_by(text).is_none()
	}

	/// `text` whole where it fits, else in parts.
	fn split(&self, text: &str) -> Vec<String> {
		let mut parts = Vec::new();
		let mut rest = text.to_string();
		while !self.fits(&rest) {
			let (part, open) = self.take(&rest);
			// one character is past the limit, so the vendor refuses it
			if part.is_empty() {
				break;
			}
			let after = rest[part.len()..].trim_start_matches(['\n', ' ']);
			let next = match &open {
				Some(opening) => format!("{opening}\n{after}"),
				None => after.to_string(),
			};
			// a limit smaller than the line opening a block, never reached
			if next.len() >= rest.len() {
				break;
			}
			parts.push(match open {
				Some(_) => format!("{}\n{}", part.trim_end(), Self::FENCE),
				None => part.trim_end().to_string(),
			});
			rest = next;
		}
		if !rest.is_empty() || parts.is_empty() {
			parts.push(rest);
		}
		parts
	}

	/// The start of `text` that fits, ending at the best break in it, and the
	/// line opening the code block it ends inside, if it does.
	fn take(&self, text: &str) -> (String, Option<String>) {
		// the longest start that fits with a fence to close it
		let ends = text
			.char_indices()
			.map(|(at, char)| at + char.len_utf8())
			.collect::<Vec<_>>();
		let fitting = ends.partition_point(|end| {
			self.fits(&format!("{}\n{}", &text[..*end], Self::FENCE))
		});
		let Some(longest) =
			fitting.checked_sub(1).map(|index| &text[..ends[index]])
		else {
			return (String::new(), None);
		};
		// a break in the first half makes a needlessly short part
		let end = ["\n\n", "\n", " "]
			.iter()
			.filter_map(|at| longest.rfind(at))
			.find(|end| *end > longest.len() / 2)
			.unwrap_or(longest.len());
		let part = &longest[..end];
		(part.to_string(), Self::open_block(part))
	}

	/// The line opening the code block `text` ends inside.
	fn open_block(text: &str) -> Option<String> {
		text.lines().fold(None, |open, line| {
			match line.trim_start().starts_with(Self::FENCE) {
				true if open.is_some() => None,
				true => Some(line.to_string()),
				false => open,
			}
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn chars(chars: usize) -> TextLimit {
		TextLimit {
			chars,
			..TextLimit::default()
		}
	}

	#[beet::test]
	fn splits_between_paragraphs_then_words() {
		let limit = chars(24);
		MarkdownSplit::new(&limit)
			.split("short")
			.xpect_eq(vec!["short".to_string()]);
		MarkdownSplit::new(&limit)
			.split("the first of it\n\nthe second of it")
			.xpect_eq(vec![
				"the first of it".to_string(),
				"the second of it".to_string(),
			]);
		for part in MarkdownSplit::new(&limit)
			.split("one two three four five six seven eight nine ten")
		{
			limit.exceeded_by(&part).xpect_none();
			part.trim().xpect_eq(part.as_str());
		}
	}

	#[beet::test]
	fn a_code_block_is_closed_and_opened_again() {
		let limit = chars(40);
		let parts = MarkdownSplit::new(&limit).split(
			"```rust\nlet first = 1;\nlet second = 2;\nlet third = 3;\n```",
		);
		parts.len().xpect_greater_than(1);
		for part in &parts {
			part.starts_with("```rust").xpect_true();
			part.ends_with("```").xpect_true();
			limit.exceeded_by(part).xpect_none();
		}
	}

	/// Remembers what it was sent, refusing a text holding `refuse`.
	#[derive(Default, Clone)]
	struct MemoryThreads(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

	impl ProductProvider for MemoryThreads {
		fn id(&self) -> &'static str { "memory" }
		fn describe(&self) -> String { "memory".into() }
	}

	impl VendorThreadProvider for MemoryThreads {
		fn lacks(&self, ability: VendorThreadAbility) -> Option<&'static str> {
			match ability {
				VendorThreadAbility::ReplyTo => None,
				_ => Some("a test has only what it tests"),
			}
		}
		fn text_limit(&self) -> TextLimit { chars(20) }
		fn me(&self) -> Reply<Actor> {
			Box::pin(async { Actor::agent().xok() })
		}
		fn send(
			&self,
			_thread: VendorThreadId,
			posts: Vec<IntoPost>,
			_reply_to: Option<VendorPostId>,
			_token: CallToken,
		) -> Reply<Vec<VendorPostId>> {
			let sent = self.0.clone();
			Box::pin(async move {
				let mut sent = sent.lock().unwrap();
				for post in posts {
					let IntoPost::Text(text) = post else { continue };
					if text.contains("refuse") {
						bevybail!("refused");
					}
					sent.push(text);
				}
				vec![VendorPostId::parse(&sent.len().to_string())?].xok()
			})
		}
		fn read_file(&self, file: VendorFile) -> Reply<MediaBytes> {
			Box::pin(async move { bevybail!("no {}", file.reference) })
		}
	}

	fn thread() -> VendorThreadId { VendorThreadId::parse("C1").unwrap() }

	#[beet::test]
	async fn a_long_text_is_several_sends() {
		let memory = MemoryThreads::default();
		let threads = VendorThreads::new(memory.clone());
		threads
			.send_split(
				thread(),
				vec!["one two three four five six".into()],
				None,
				CallToken::mint(),
			)
			.await
			.unwrap()
			.len()
			.xpect_eq(2);
		memory.0.lock().unwrap().clone().xpect_eq(vec![
			"one two three".to_string(),
			"four five six".to_string(),
		]);
		// what went is answered beside the failure
		let err = threads
			.send_split(
				thread(),
				vec!["one two three four refuse this".into()],
				None,
				CallToken::mint(),
			)
			.await
			.unwrap_err();
		matches!(
			err.downcast_ref::<VendorThreadError>(),
			Some(VendorThreadError::PartlySent { sent, .. }) if sent.len() == 1
		)
		.xpect_true();
	}

	/// A part nobody can say was sent is not told as one that was not.
	#[beet::test]
	fn tells_of_a_part_that_may_have_gone() {
		let sent = || vec![VendorPostId::parse("1").unwrap()];
		let failed = |kind| {
			ApiError {
				product: "house".into(),
				action: "send".into(),
				failure: ApiFailure::new(kind, "no"),
			}
			.into()
		};
		VendorThreadError::partly_sent(
			sent(),
			&failed(ApiFailureKind::OutcomeUnknown),
		)
		.to_string()
		.xpect_contains("the next one was is not known");
		VendorThreadError::partly_sent(
			sent(),
			&failed(ApiFailureKind::Forbidden),
		)
		.to_string()
		.xpect_eq("only the first 1 parts were sent".to_string());
	}

	#[beet::test]
	async fn refuses_what_it_lacks() {
		let threads = VendorThreads::new(MemoryThreads::default());
		threads.supports(VendorThreadAbility::List).xpect_false();
		threads
			.list(None)
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("`memory` has no List");
		let file = IntoPost::Bytes {
			media_type: MediaType::Png,
			bytes: vec![0],
			file_stem: None,
		};
		threads
			.send(thread(), vec![file], None, CallToken::mint())
			.await
			.unwrap_err()
			.to_string()
			.xpect_contains("SendFiles");
	}

	/// The files go with the last part, so they follow every word.
	#[beet::test]
	fn files_follow_the_text() {
		let sends = VendorThreads::split(
			vec!["one two three four five six".into(), IntoPost::Bytes {
				media_type: MediaType::Png,
				bytes: vec![0],
				file_stem: None,
			}],
			&chars(20),
		);
		sends.len().xpect_eq(2);
		sends[0].len().xpect_eq(1);
		sends[1].len().xpect_eq(2);
	}
}
