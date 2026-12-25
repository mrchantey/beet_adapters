//! [`ImapMail`], a mailbox on [`MailClient`].
use crate::api::*;
use crate::command::*;
use crate::folder::*;
use crate::headers::*;
use crate::ids::*;
use crate::reply::*;
use crate::search::*;
use crate::submission::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
// named, since beet's prelude holds others
use beet_adapters_core::prelude::MailAddress;
use beet_adapters_core::prelude::MailProvider;
use std::cmp::Reverse;

#[derive(Clone)]
pub(crate) struct ImapMail {
	pub api: ImapApi,
	pub submission: Option<Submission>,
	/// Who it is of, ie `ann@example.com at imap.example.com`.
	pub mailbox: SmolStr,
}

/// Where its mail is handed in.
#[derive(Clone)]
pub(crate) struct Submission {
	pub client: ApiClient,
	/// Whether what is sent is put in Sent for it.
	pub keeps_sent: bool,
}

/// A mail found, by what its listing is ordered by.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct FoundMail {
	received: Reverse<i64>,
	folder: SmolStr,
	uid: Reverse<u32>,
}

impl FoundMail {
	fn cursor(&self) -> PageCursor {
		PageCursor::new(format!(
			"{}.{}.{}",
			self.received.0, self.uid.0, self.folder
		))
	}

	fn parse(cursor: &PageCursor) -> Result<Self> {
		let mut parts = cursor.as_str().splitn(3, '.');
		let mut next = || parts.next().unwrap_or_default();
		Self {
			received: Reverse(next().parse()?),
			uid: Reverse(next().parse()?),
			folder: next().into(),
		}
		.xok()
	}
}

impl ImapMail {
	/// How many mails a page lists.
	pub const PAGE: usize = 50;
	/// How often what repeats nothing is tried, once a mail has been sent.
	const TRIES: usize = 3;
	const SENT: FolderRef = FolderRef::Role(FolderRole::Sent);
	const DRAFTS: FolderRef = FolderRef::Role(FolderRole::Drafts);
	/// What a [`DraftId`] begins with that is made of its `Message-ID`, which
	/// outlasts the mail program that writes the draft anew to change it.
	const DRAFT: &'static str = "m.";

	// ---- reading ----

	/// The folders searched where none is named, those of everything last, so
	/// that a mail is told of where it is kept.
	async fn everywhere(&self) -> Result<Vec<ImapFolder>> {
		let mut folders = self.api.known_folders().await?;
		folders.retain(ImapFolder::is_everywhere);
		folders.sort_by_key(|folder| {
			(folder.is_view(), folder.role == Some(FolderRole::Sent))
		});
		folders.xok()
	}

	async fn list_page(
		&self,
		search: MailSearch,
		page: Option<PageCursor>,
	) -> Result<Paged<MailSummary>> {
		let after = page.as_ref().map(FoundMail::parse).transpose()?;
		let is_everywhere = search.folder.is_none();
		let folders = match &search.folder {
			Some(place) => vec![self.api.folder(place).await?],
			None => self.everywhere().await?,
		};
		// 1. all there is, by when it arrived, each mail told once
		let mut found = Vec::new();
		let mut places = HashMap::new();
		let mut told = HashSet::new();
		for folder in folders {
			let command = search_command(&search);
			let (validity, uids) =
				self.api.search(&folder.name, command).await?;
			let mails = self
				.api
				.known_mails(&folder.name, validity, &uids, is_everywhere)
				.await?;
			let id = SmolStr::new(folder.id().as_str());
			found.extend(
				mails
					.into_iter()
					.filter(|(_, mail)| {
						search
							.received
							.is_none_or(|range| range.contains(mail.received))
					})
					.filter(|(_, mail)| match &mail.message_id {
						Some(Some(message_id)) if is_everywhere => {
							told.insert(message_id.clone())
						}
						_ => true,
					})
					.map(|(uid, mail)| FoundMail {
						received: Reverse(mail.received.millis()),
						folder: id.clone(),
						uid: Reverse(uid),
					}),
			);
			places.insert(id, (folder, validity));
		}
		found.sort();
		// 2. a page of it, read
		let start = after
			.map(|after| found.partition_point(|mail| *mail <= after))
			.unwrap_or_default();
		let shown = found.iter().skip(start).take(Self::PAGE);
		let shown = shown
			.map(|mail| MailPlace {
				folder: places[&mail.folder].0.name.clone(),
				validity: places[&mail.folder].1,
				uid: mail.uid.0,
			})
			.collect::<Vec<_>>();
		let next = (start + shown.len() < found.len())
			.then(|| found[start + shown.len() - 1].cursor());
		Paged {
			items: self.summaries(shown).await?,
			next,
		}
		.xok()
	}

	/// What a list says of each of `places`, in their order, those gone since
	/// left out.
	async fn summaries(
		&self,
		places: Vec<MailPlace>,
	) -> Result<Vec<MailSummary>> {
		let preview = match self.api.can("PREVIEW").await? {
			// what it has at hand (https://www.rfc-editor.org/rfc/rfc8970.html)
			true => " PREVIEW (LAZY)",
			false => "",
		};
		let items = format!(
			"(UID FLAGS INTERNALDATE BODY.PEEK[HEADER.FIELDS {}]{preview})",
			MailHeaders::LISTED
		);
		// 1. those of each folder together
		let mut folders = Vec::<(Bytes, u32, Vec<u32>)>::new();
		for place in &places {
			match folders.iter_mut().find(|(name, ..)| *name == place.folder) {
				Some((_, _, uids)) => uids.push(place.uid),
				None => {
					folders.push((place.folder.clone(), place.validity, vec![
						place.uid,
					]))
				}
			}
		}
		let mut read = HashMap::new();
		for (folder, validity, uids) in folders {
			let job = UidSet::new(uids).split().into_iter().fold(
				ImapJob::examine(&folder),
				|job, set| {
					job.and(
						ImapCommand::new("UID FETCH").word(set).word(&items),
					)
				},
			);
			let reply = self.api.read("list mail", job).await?;
			if self.api.validity("list mail", &reply)? != validity {
				continue;
			}
			for mail in reply.fetched() {
				let place = MailPlace {
					folder: folder.clone(),
					validity,
					uid: mail.uid,
				};
				let headers = mail
					.body
					.as_deref()
					.map(MailHeaders::parse)
					.unwrap_or_default();
				if let Some(state) = Self::state(&place, &mail, &headers) {
					read.insert(
						place,
						MailSummary::from_headers(
							state,
							headers.iter(),
							mail.preview,
						),
					);
				}
			}
		}
		// 2. as they were asked for
		places
			.iter()
			.filter_map(|place| read.remove(place))
			.collect::<Vec<_>>()
			.xok()
	}

	/// `None` for a mail that is gone, though not yet cleared away.
	fn state(
		place: &MailPlace,
		mail: &ImapFetch,
		headers: &MailHeaders,
	) -> Option<MailState> {
		if mail.has_flag("\\Deleted") {
			return None;
		}
		MailState {
			id: place.id(),
			thread: headers.thread(),
			folders: vec![FolderId::parse(&escape(&place.folder)).ok()?],
			received: mail.received?,
			read: mail.has_flag("\\Seen"),
			flagged: mail.has_flag("\\Flagged"),
		}
		.xsome()
	}

	async fn mime(&self, place: &MailPlace) -> Result<Option<MimeMail>> {
		let job = ImapJob::examine(&place.folder).and(
			ImapCommand::new("UID FETCH")
				.word(place.uid)
				.word("(UID FLAGS INTERNALDATE BODY.PEEK[])"),
		);
		let reply = match self.api.read("read mail", job).await {
			Err(err) if is_missing(&err) => return None.xok(),
			reply => reply?,
		};
		if self.api.validity("read mail", &reply)? != place.validity {
			return None.xok();
		}
		reply
			.fetched()
			.into_iter()
			.find(|mail| mail.uid == place.uid)
			.and_then(|mail| {
				let mime = mail.body.clone()?;
				let headers = MailHeaders::parse(&mime);
				let state = Self::state(place, &mail, &headers)?;
				Some(MimeMail { state, mime })
			})
			.xok()
	}

	/// The mail of this `Message-ID` in `folder`, the latest where it is there
	/// twice.
	async fn find_in(
		&self,
		folder: &ImapFolder,
		message_id: &MailMessageId,
	) -> Result<Option<MailPlace>> {
		let command = message_command(message_id);
		let (validity, uids) = self.api.search(&folder.name, command).await?;
		uids.last()
			.map(|uid| MailPlace {
				folder: folder.name.clone(),
				validity,
				uid: *uid,
			})
			.xok()
	}

	async fn thread_mails(
		&self,
		thread: MailThreadId,
	) -> Result<Vec<MailSummary>> {
		let missing = || {
			self.api.missing(
				"read thread",
				format!("the mailbox has no mail thread `{thread}`"),
			)
		};
		let first = unescape(thread.as_str())
			.and_then(|first| String::from_utf8(first).ok())
			.filter(|first| MailMessageId::parse(first).is_ok())
			.ok_or_else(missing)?;
		let mut places = Vec::new();
		for folder in self.everywhere().await? {
			let (validity, uids) = self
				.api
				.search(&folder.name, thread_command(&first))
				.await?;
			places.extend(uids.into_iter().map(|uid| MailPlace {
				folder: folder.name.clone(),
				validity,
				uid,
			}));
		}
		let mut told = HashSet::new();
		let mut mails = self.summaries(places).await?;
		mails.retain(|mail| {
			mail.state.thread.as_ref() == Some(&thread)
				&& mail
					.message_id
					.as_ref()
					.is_none_or(|id| told.insert(id.clone()))
		});
		if mails.is_empty() {
			return Err(missing());
		}
		mails.sort_by_key(|mail| mail.state.received);
		mails.xok()
	}

	// ---- changing ----

	/// What the server holds of a mail that is about to be changed, since a
	/// change to one that is not there is answered as if it were.
	///
	/// # Errors
	/// Errors where it is not there.
	async fn standing(
		&self,
		action: &'static str,
		place: &MailPlace,
	) -> Result<ImapFetch> {
		let job = ImapJob::examine(&place.folder).and(
			ImapCommand::new("UID FETCH")
				.word(place.uid)
				.word("(UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])"),
		);
		let reply = self.api.read(action, job).await?;
		let is_valid = self.api.validity(action, &reply)? == place.validity;
		reply
			.fetched()
			.into_iter()
			.find(|mail| mail.uid == place.uid)
			.filter(|mail| is_valid && !mail.has_flag("\\Deleted"))
			.ok_or_else(|| self.api.missing_mail(action, place))
	}

	async fn set_mark(
		&self,
		place: MailPlace,
		mark: MailMark,
		on: bool,
	) -> Result {
		self.standing("mark mail", &place).await?;
		let sign = if on { '+' } else { '-' };
		let flag = match mark {
			MailMark::Read => "\\Seen",
			MailMark::Flagged => "\\Flagged",
		};
		let job = ImapJob::select(&place.folder).and(
			ImapCommand::new("UID STORE")
				.word(place.uid)
				.word(format!("{sign}FLAGS.SILENT ({flag})")),
		);
		self.api.read("mark mail", job).await?;
		OK
	}

	/// The folder `place` names, which mail may be moved through.
	async fn folder_to_move(&self, place: &FolderRef) -> Result<ImapFolder> {
		let folder = self.api.folder(place).await?;
		match (folder.takes_mail(), &folder.role) {
			(false, Some(role)) => {
				Err(MailError::NoFolder { role: role.clone() }.into())
			}
			_ => folder.xok(),
		}
	}

	async fn move_mail(
		&self,
		place: MailPlace,
		from: FolderRef,
		to: FolderRef,
	) -> Result<MailId> {
		const MOVE: &str = "move mail";
		// 1. where from and to
		for role in [&from, &to] {
			if let FolderRef::Role(
				role @ (FolderRole::Sent | FolderRole::Drafts),
			) = role
			{
				return Err(MailError::NoFolder { role: role.clone() }.into());
			}
		}
		let from = self.folder_to_move(&from).await?;
		let to = self.folder_to_move(&to).await?;
		if place.folder != from.name {
			return Err(self.api.missing_mail(MOVE, &place));
		}
		let mail = self.standing(MOVE, &place).await?;
		if from == to {
			return place.id().xok();
		}
		let message_id = mail
			.body
			.as_deref()
			.map(MailHeaders::parse)
			.and_then(|headers| headers.message_id());
		// 2. what is there already, to know what comes
		let job = ImapJob::examine(&to.name);
		let before = self.api.read(MOVE, job).await?.number("UIDNEXT");
		// 3. moved, which done again finds nothing left to move
		let select = ImapJob::select(&from.name);
		let moved = match self.api.can("MOVE").await? {
			true => {
				let job = select.and(
					ImapCommand::new("UID MOVE")
						.word(place.uid)
						.string(&to.name),
				);
				self.api.read(MOVE, job).await?
			}
			false => {
				let job = select.and(
					ImapCommand::new("UID COPY")
						.word(place.uid)
						.string(&to.name),
				);
				let resend = Resend::Once {
					look: "look in the folder it was to go to",
				};
				let copied = self.api.run(MOVE, job, resend).await?;
				self.remove(MOVE, &place).await?;
				copied
			}
		};
		// 4. under what id, which most servers say
		// (https://www.rfc-editor.org/rfc/rfc4315.html#section-3)
		let said = moved.code("COPYUID").and_then(|code| {
			let mut words = code.split_ascii_whitespace();
			let validity = words.next()?.parse().ok()?;
			let uid = UidSet::parse(words.nth(1)?)?.uids().next()?;
			Some((validity, uid))
		});
		let (validity, uid) = match said {
			Some(said) => said,
			None => {
				let next = before.unwrap_or(1);
				let mut command = ImapCommand::new("UID SEARCH UID")
					.word(format!("{next}:*"));
				if let Some(message_id) = &message_id {
					command = command
						.word("HEADER MESSAGE-ID")
						.string(format!("<{message_id}>"));
				}
				let (validity, uids) =
					self.api.search(&to.name, command).await?;
				// the last of all is in every range that ends in `*`
				let uid = uids.last().filter(|uid| **uid >= next);
				let uid = uid.ok_or_else(|| {
					bevyhow!(
						"the mail was moved, and the server does not say \
						 where it is now: look in `{}`",
						to.path.join("/")
					)
				})?;
				(validity, *uid)
			}
		};
		MailPlace {
			folder: to.name,
			validity,
			uid,
		}
		.id()
		.xok()
	}

	/// Mark a mail as gone and clear it away, where the server can do so
	/// without every other so marked.
	async fn remove(&self, action: &'static str, place: &MailPlace) -> Result {
		let job = ImapJob::select(&place.folder).and(
			ImapCommand::new("UID STORE")
				.word(place.uid)
				.word("+FLAGS.SILENT (\\Deleted)"),
		);
		let job = match self.api.can("UIDPLUS").await? {
			true => job.and(ImapCommand::new("UID EXPUNGE").word(place.uid)),
			false => job,
		};
		self.api.read(action, job).await?;
		OK
	}

	// ---- writing ----

	fn submission(&self) -> Result<&Submission> {
		self.submission
			.as_ref()
			.ok_or_else(|| bevyhow!("the account names no server to send by"))
	}

	/// Hand a mail in to be sent.
	async fn submit(
		&self,
		action: &'static str,
		from: &MailAddress,
		to: &[MailAddress],
		mime: &[u8],
	) -> Result {
		let client = &self.submission()?.client;
		// a copy is kept only once it is known to be sent
		let resend = Resend::Once {
			look: "ask those it was to, since no copy was put in Sent",
		};
		let request = SmtpJob::request(from, to, mime)?;
		let response = client.send(action, request, resend).await?;
		match SmtpReply::parse(&response.body)
			.is_some_and(|reply| reply.is_taken())
		{
			true => OK,
			false => Err(unread(client.product(), action, resend, "SMTP")),
		}
	}

	/// Put a mail that has been sent in Sent, where the server has not. What
	/// goes wrong is only warned of, the mail being sent.
	async fn keep_sent(
		&self,
		sent: Option<ImapFolder>,
		message_id: &MailMessageId,
		mime: &[u8],
	) {
		let Some(sent) = sent else {
			warn!("a mail was sent, and the mailbox has no Sent to keep it in");
			return;
		};
		let keep = async || -> Result {
			if self.find_in(&sent, message_id).await?.is_some() {
				return OK;
			}
			self.append(&sent, "(\\Seen)", mime, "keep sent mail").await
		};
		// each time looking first, so that a lost answer keeps no second copy
		let mut failure = None;
		for _ in 0..Self::TRIES {
			match keep().await {
				Ok(()) => return,
				Err(err) => failure = Some(err),
			}
		}
		if let Some(failure) = failure {
			warn!("a mail was sent, and no copy put in Sent: {failure}");
		}
	}

	async fn append(
		&self,
		folder: &ImapFolder,
		flags: &str,
		mime: &[u8],
		action: &'static str,
	) -> Result {
		let job = ImapJob::new(
			ImapCommand::new("APPEND")
				.string(&folder.name)
				.word(flags)
				.mail(mime),
		);
		let resend = Resend::Once {
			look: "look in the folder it was to be kept in",
		};
		self.api.run(action, job, resend).await?;
		OK
	}

	/// The folder of what is sent, `None` where the server keeps it by itself
	/// or there is none. Asked for before a mail is sent, since nothing may
	/// fail after.
	async fn sent_folder(&self) -> Result<Option<ImapFolder>> {
		match self.api.folder(&Self::SENT).await {
			Ok(folder) => folder.xsome().xok(),
			Err(err) if err.is::<MailError>() => None.xok(),
			Err(err) => Err(err),
		}
	}

	async fn send_mail(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Result<MailMessageId> {
		let keeps_sent = self.submission()?.keeps_sent;
		let message_id = mail.message_id(&token)?;
		let (to, mime) = mail.to_smtp(&token)?;
		let copy = mail.to_mime(&token)?;
		let sent = self.sent_folder().await?;
		self.submit("send mail", &mail.from, &to, &mime).await?;
		if !keeps_sent {
			self.keep_sent(sent, &message_id, &copy).await;
		}
		message_id.xok()
	}

	async fn keep_draft(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Result<DraftId> {
		let message_id = mail.message_id(&token)?;
		let mime = mail.to_mime(&token)?;
		let drafts = self.api.folder(&Self::DRAFTS).await?;
		self.append(&drafts, "(\\Draft \\Seen)", &mime, "keep draft")
			.await?;
		let id = escape(message_id.as_str().as_bytes());
		DraftId::parse(&format!("{}{id}", Self::DRAFT))
	}

	/// Where a draft now is.
	async fn find_draft(&self, draft: &DraftId) -> Result<Option<MailPlace>> {
		let drafts = self.api.folder(&Self::DRAFTS).await?;
		match draft.as_str().strip_prefix(Self::DRAFT) {
			Some(id) => {
				let id = unescape(id)
					.and_then(|id| String::from_utf8(id).ok())
					.unwrap_or_default();
				self.find_in(&drafts, &MailMessageId::parse(&id)?).await
			}
			None => MailPlace::parse(draft.as_str())?
				.xsome()
				.filter(|place| place.folder == drafts.name)
				.xok(),
		}
	}

	async fn send_kept_draft(
		&self,
		draft: DraftId,
		token: CallToken,
	) -> Result<MailMessageId> {
		const SEND: &str = "send draft";
		let keeps_sent = self.submission()?.keeps_sent;
		// 1. as it now stands
		let place = self.find_draft(&draft).await?;
		let mail = match &place {
			Some(place) => self.mime(place).await?,
			None => None,
		};
		let (Some(place), Some(mail)) = (place, mail) else {
			return Err(self
				.api
				.missing(SEND, format!("Drafts holds no `{draft}`")));
		};
		let headers = MailHeaders::parse(&mail.mime);
		let (from, to, mut mime) = mail.to_smtp()?;
		let message_id = match headers.message_id() {
			Some(message_id) => message_id,
			// a mail program may leave it to be written now
			None => {
				let domain = from.address.rsplit('@').next();
				let message_id = MailMessageId::parse(&format!(
					"{}@{}",
					token.vendor_key(),
					domain.unwrap_or_default()
				))?;
				mime = [
					format!("Message-ID: <{message_id}>\r\n").as_bytes(),
					&mime,
				]
				.concat()
				.into();
				message_id
			}
		};
		// 2. sent, a copy kept that says who was told of it unseen
		let sent = self.sent_folder().await?;
		self.submit(SEND, &from, &to, &mime).await?;
		if !keeps_sent {
			let copy = [hidden_lines(&mail.mime), mime.to_vec()].concat();
			self.keep_sent(sent, &message_id, &copy).await;
		}
		// 3. a draft no more
		let mut failure = None;
		for _ in 0..Self::TRIES {
			match self.remove(SEND, &place).await {
				Ok(()) => return message_id.xok(),
				Err(err) => failure = Some(err),
			}
		}
		if let Some(failure) = failure {
			warn!("a draft was sent, and is still in Drafts: {failure}");
		}
		message_id.xok()
	}
}

/// The `Bcc` of `mime` as it stands, folded as it was, since a line made one
/// may be longer than a mail's can be
/// ([RFC 5322](https://www.rfc-editor.org/rfc/rfc5322.html#section-2.1.1)).
fn hidden_lines(mime: &[u8]) -> Vec<u8> {
	let mut is_hidden = false;
	mime.split_inclusive(|byte| *byte == b'\n')
		.take_while(|line| !line.trim_ascii().is_empty())
		.filter(|line| {
			// a line begun by a space goes on with the one before it
			if !matches!(line.first(), Some(b' ' | b'\t')) {
				let name = line.split(|byte| *byte == b':').next();
				let name = name.unwrap_or_default().trim_ascii();
				is_hidden = name.eq_ignore_ascii_case(b"bcc");
			}
			is_hidden
		})
		.flatten()
		.copied()
		.collect()
}

/// Whether what was asked for is not there.
fn is_missing(err: &BevyError) -> bool {
	err.downcast_ref::<ApiError>()
		.is_some_and(|err| err.failure.kind == ApiFailureKind::NotFound)
}

impl ProductProvider for ImapMail {
	fn id(&self) -> &'static str { "imap" }
	fn describe(&self) -> String { format!("the mail of {}", self.mailbox) }
}

impl MailProvider for ImapMail {
	fn lacks(&self, ability: MailAbility) -> Option<&'static str> {
		match (ability, &self.submission) {
			(MailAbility::Send, None) => Some(
				"IMAP itself sends nothing, and the account names no `smtp` \
				 server that would",
			),
			_ => None,
		}
	}

	fn folders(&self) -> Reply<Vec<MailFolder>> {
		let this = self.clone();
		Box::pin(async move {
			this.api
				.folders()
				.await?
				.into_iter()
				.map(|folder| MailFolder {
					id: folder.id(),
					path: folder.path,
					role: folder.role,
				})
				.collect::<Vec<_>>()
				.xok()
		})
	}

	fn list(
		&self,
		search: MailSearch,
		page: Option<PageCursor>,
	) -> Reply<Paged<MailSummary>> {
		let this = self.clone();
		Box::pin(async move { this.list_page(search, page).await })
	}

	fn get_mime(&self, id: MailId) -> Reply<Option<MimeMail>> {
		let this = self.clone();
		Box::pin(
			async move { this.mime(&MailPlace::parse(id.as_str())?).await },
		)
	}

	fn find(
		&self,
		folder: FolderRef,
		message_id: MailMessageId,
	) -> Reply<Option<MailId>> {
		let this = self.clone();
		Box::pin(async move {
			let folder = this.api.folder(&folder).await?;
			this.find_in(&folder, &message_id)
				.await?
				.map(|place| place.id())
				.xok()
		})
	}

	fn mark(&self, id: MailId, mark: MailMark, on: bool) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			let place = MailPlace::parse(id.as_str())?;
			this.set_mark(place, mark, on).await
		})
	}

	fn move_to(
		&self,
		id: MailId,
		from: FolderRef,
		to: FolderRef,
	) -> Reply<MailId> {
		let this = self.clone();
		Box::pin(async move {
			let place = MailPlace::parse(id.as_str())?;
			this.move_mail(place, from, to).await
		})
	}

	fn thread(&self, thread: MailThreadId) -> Reply<Vec<MailSummary>> {
		let this = self.clone();
		Box::pin(async move { this.thread_mails(thread).await })
	}

	fn send(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<MailMessageId> {
		let this = self.clone();
		Box::pin(async move { this.send_mail(mail, token).await })
	}

	fn create_draft(
		&self,
		mail: OutgoingMail,
		token: CallToken,
	) -> Reply<DraftId> {
		let this = self.clone();
		Box::pin(async move { this.keep_draft(mail, token).await })
	}

	fn send_draft(
		&self,
		draft: DraftId,
		token: CallToken,
	) -> Reply<MailMessageId> {
		let this = self.clone();
		Box::pin(async move { this.send_kept_draft(draft, token).await })
	}
}
