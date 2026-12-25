//! The suite of [`MailClient`].
use super::*;
use crate::prelude::*;
// named, since beet's prelude holds others
use crate::prelude::Mail;
use crate::prelude::MailAddress;
use beet::exports::futures_lite::StreamExt;
use beet::prelude::*;

/// What a mock holds for the suite of [`MailClient`].
#[derive(Debug, Clone)]
pub struct MailMockIds {
	/// Every mail of the inbox, the newest first: at least three pages, one of
	/// them read and one unread.
	pub inbox: Vec<MailId>,
	/// From the instant one mail of the inbox arrived until the instant a later
	/// one did, with another between them. Where the adapter itself drops what
	/// arrived outside it, one page before the last holds nothing else, so it
	/// answers an empty page.
	pub received: TimeRange,
	/// An empty folder of the person's own that mail may be moved into.
	pub folder: FolderId,
	/// A mail thread, any at all where the product lacks
	/// [`MailAbility::Threads`].
	pub thread: MailThreadId,
	/// Its mails, at least two, all in the inbox, the oldest first.
	pub of_thread: Vec<MailId>,
	/// An address the account may send from.
	pub address: MailAddress,
}

impl ContractSuite for MailClient {
	type MockIds = MailMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = MailSuite {
				checks: ContractChecks::new(&mock),
				mock,
				handle,
				ids,
			};
			suite.folders().await?;
			suite.listings().await?;
			suite.reads().await?;
			suite.marks().await?;
			suite.threads().await?;
			suite.sends().await?;
			suite.drafts().await?;
			// last, a move replacing the ids the others use
			suite.moves().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct MailSuite {
	checks: ContractChecks,
	mock: MockTransport,
	handle: MailClient,
	ids: MailMockIds,
}

impl MailSuite {
	const INBOX: FolderRef = FolderRef::Role(FolderRole::Inbox);
	const SENT: FolderRef = FolderRef::Role(FolderRole::Sent);
	const DRAFTS: FolderRef = FolderRef::Role(FolderRole::Drafts);
	const ARCHIVE: FolderRef = FolderRef::Role(FolderRole::Archive);
	const TRASH: FolderRef = FolderRef::Role(FolderRole::Trash);
	/// A word no mail holds.
	const NOWHERE: &'static str = "Xylorimba";
	/// How many drafts are made ready to be sent, more than one act of sending
	/// is tried.
	const DRAFTS_READY: usize = 24;

	/// Every folder once, its parents before it.
	async fn folders(&self) -> Result {
		let folders = self.checks.ok("folders", self.handle.folders().await)?;
		let place = |path: &[SmolStr]| {
			folders.iter().position(|folder| folder.path == path)
		};
		for (index, folder) in folders.iter().enumerate() {
			if folders[..index].iter().any(|other| other.id == folder.id) {
				bevybail!("`folders` names `{}` twice", folder.id);
			}
			let Some((_, parent)) = folder.path.split_last() else {
				bevybail!("`folders` gives `{}` no name", folder.id);
			};
			if place(parent).is_some_and(|parent| parent > index) {
				bevybail!("`folders` names `{}` before its parent", folder.id);
			}
		}
		let inboxes = folders
			.iter()
			.filter(|folder| folder.role == Some(FolderRole::Inbox))
			.count();
		self.expect("folders", "one inbox", inboxes == 1)?;
		let is_own = folders.iter().any(|folder| {
			folder.id == self.ids.folder && folder.role.is_none()
		});
		self.expect("folders", "folder of the person's own", is_own)
	}

	/// The inbox is listed once over all its pages, and each condition holds.
	async fn listings(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		// 1. every mail, the newest first
		let inbox = MailSearch::default();
		let all = checks
			.pages("list", |page| handle.list(inbox.clone(), page))
			.await?;
		self.expect_mails("list", &all, &ids.inbox)?;
		let is_ordered = all
			.windows(2)
			.all(|pair| pair[0].state.received >= pair[1].state.received);
		self.expect("list", "newest mail first", is_ordered)?;

		// 2. those unread alone
		let unread = Self::ids_where(&all, |mail| !mail.state.read);
		if unread.is_empty() || unread.len() == all.len() {
			bevybail!("give the inbox of the mock a mail read and one unread");
		}
		let found = self
			.list(MailSearch {
				unread: true,
				..inbox.clone()
			})
			.await?;
		self.expect_mails("list` of `unread", &found, &unread)?;

		// 3. those of a time, to the instant
		let range = ids.received;
		let within =
			Self::ids_where(&all, |mail| range.contains(mail.state.received));
		let is_at = |at| all.iter().any(|mail| mail.state.received == at);
		if within.is_empty() || !is_at(range.since) || !is_at(range.until) {
			bevybail!(
				"start and end the time range of the mock as a mail arrives"
			);
		}
		let found = self
			.list(MailSearch {
				received: Some(range),
				..inbox.clone()
			})
			.await?;
		self.expect_mails("list` of `received", &found, &within)?;

		// 4. each condition on what a mail says
		let Some((mail, from, to)) = all.iter().find_map(|mail| {
			let from = mail.from.first()?.address.clone();
			let to = mail.to.first()?.address.clone();
			let is_plain = !mail.subject.is_empty() && mail.subject.is_ascii();
			is_plain.then_some((mail, from, to))
		}) else {
			bevybail!("give the inbox of the mock a mail with plain headers");
		};
		let subject = SmolStr::new(&mail.subject);
		type SetCondition = fn(&mut MailSearch, SmolStr);
		let conditions: [(&str, SmolStr, SetCondition); 4] = [
			("list` of `from", from, |search, word| {
				search.from = Some(word)
			}),
			("list` of `to", to, |search, word| search.to = Some(word)),
			("list` of `subject", subject.clone(), |search, word| {
				search.subject = Some(word)
			}),
			("list` of `text", subject, |search, word| {
				search.text = Some(word)
			}),
		];
		for (what, word, set) in conditions {
			let mut search = inbox.clone();
			set(&mut search, word);
			let found = self.list(search).await?;
			let is_found =
				found.iter().any(|one| one.state.id == mail.state.id);
			self.expect(what, "mail that meets it", is_found)?;
			let mut search = inbox.clone();
			set(&mut search, Self::NOWHERE.into());
			let found = self.list(search).await?;
			self.expect(what, "refusal of all others", found.is_empty())?;
		}

		// 5. wherever they are
		let everywhere = MailSearch {
			folder: None,
			..inbox
		};
		let found = checks
			.ability(
				"list` of no `folder",
				handle.supports(MailAbility::SearchEverywhere),
				handle.list(everywhere.clone(), None),
			)
			.await?;
		if found.is_some() {
			let found = self.list(everywhere).await?;
			let has_all = ids
				.inbox
				.iter()
				.all(|id| found.iter().any(|mail| mail.state.id == *id));
			self.expect("list` of no `folder", "whole inbox", has_all)?;
		}
		OK
	}

	/// Each read, met by every way a vendor refuses one.
	async fn reads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let listed = self.list(MailSearch::default()).await?;
		let Some(listed) = listed
			.into_iter()
			.find(|mail| !mail.state.read && mail.message_id.is_some())
		else {
			bevybail!("give an unread mail of the mock a `Message-ID`");
		};
		let id = listed.state.id.clone();
		let message_id = listed.message_id.clone().unwrap();
		// 1. a mail reads as it was listed, and is no more read for it
		let mail = self.read("read", &id).await?;
		let is_same = mail.message_id == listed.message_id
			&& mail.from == listed.from
			&& mail.to == listed.to
			&& mail.subject == listed.subject;
		self.expect("read", "headers as `list` has them", is_same)?;
		let again = self.read("read", &id).await?;
		self.expect("read", "state as `list` has it", {
			mail.state == listed.state && again.state == listed.state
		})?;
		// 2. it is found where it is and nowhere else
		let find = |folder: FolderRef, message_id: &str| {
			let message_id = MailMessageId::parse(message_id);
			async move { checks.ok("find", handle.find(folder, message_id?).await) }
		};
		let found = find(Self::INBOX, message_id.as_str()).await?;
		self.expect("find", "mail", found.as_ref() == Some(&id))?;
		let own = FolderRef::Id(ids.folder.clone());
		let elsewhere = find(own.clone(), message_id.as_str()).await?;
		self.expect("find", "folder", elsewhere.is_none())?;
		let nobody = find(Self::INBOX, "nobody@example.com").await?;
		self.expect("find", "none where there is none", nobody.is_none())?;
		// 3. each way it is refused
		checks.read("folders", || handle.folders()).await?;
		checks
			.read("list", || handle.list(MailSearch::default(), None))
			.await?;
		checks.read("read", || handle.get_mime(id.clone())).await?;
		checks
			.read("find", || handle.find(Self::INBOX, message_id.clone()))
			.await?;
		checks
			.missing("read", || handle.get_mime(id.clone()))
			.await?;
		checks
			.missing_parent("list", || {
				let search = MailSearch {
					folder: Some(own.clone()),
					..default()
				};
				handle.list(search, None)
			})
			.await?;
		checks
			.missing_parent("mark", || {
				handle.mark(id.clone(), MailMark::Flagged, true)
			})
			.await
	}

	/// Each mark is set and taken off, twice over, and leaves the rest as it
	/// was.
	async fn marks(&self) -> Result {
		let Some(id) = self.ids.inbox.last() else {
			bevybail!("the inbox of the mock holds no mail");
		};
		let before = self.read("read", id).await?.state;
		for (mark, was) in [
			(MailMark::Read, before.read),
			(MailMark::Flagged, before.flagged),
		] {
			for on in [!was, !was, was] {
				let marked = self.handle.mark(id.clone(), mark, on).await;
				self.checks.ok("mark", marked)?;
				let mut expected = before.clone();
				match mark {
					MailMark::Read => expected.read = on,
					MailMark::Flagged => expected.flagged = on,
				}
				let state = self.read("read", id).await?.state;
				self.expect("mark", "mark alone", state == expected)?;
			}
		}
		OK
	}

	/// A mail thread is listed, the oldest first.
	async fn threads(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let has = handle.supports(MailAbility::Threads);
		let ask = || handle.thread(ids.thread.clone());
		let Some(mails) = checks.ability("thread", has, ask()).await? else {
			return OK;
		};
		self.expect_mails("thread", &mails, &ids.of_thread)?;
		let is_its = mails
			.iter()
			.all(|mail| mail.state.thread.as_ref() == Some(&ids.thread));
		self.expect("thread", "thread on each mail", is_its)?;
		checks.read("thread", ask).await?;
		checks.missing_parent("thread", ask).await
	}

	/// A mail is sent as it was written, once for each token, whatever becomes
	/// of the reply.
	async fn sends(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			..
		} = self;
		let has = handle.supports(MailAbility::Send);
		let mail = self.full(&Self::title(checks.next_act()));
		let token = CallToken::mint();
		let sent = checks
			.ability("send", has, handle.send(mail.clone(), token.clone()))
			.await?;
		let Some(sent) = sent else {
			return OK;
		};
		// 1. read back from Sent, by the id it answered
		let is_minted = sent == mail.message_id(&token)?;
		self.expect("send", "`Message-ID` of its token", is_minted)?;
		self.expect_kept("send", Self::SENT, &sent, &mail).await?;
		// 2. an answer goes in the thread it answers
		if handle.supports(MailAbility::Threads)
			&& let Some(answered) = ids.of_thread.last()
		{
			let answered = self.read("read", answered).await?;
			let reply = OutgoingMail::reply_to(
				&answered,
				ids.address.clone(),
				"It is noted.",
			);
			let sent = handle.send(reply, CallToken::mint()).await;
			let sent = checks.ok("send", sent)?;
			let mails = handle.thread(ids.thread.clone()).await;
			let mails = checks.ok("thread", mails)?;
			let last = mails.last().and_then(|mail| mail.message_id.as_ref());
			self.expect("send` of a reply", "thread", last == Some(&sent))?;
		}
		// 3. once
		checks
			.act(
				"send",
				false,
				|act, token| {
					handle.send(self.outgoing(&Self::title(act)), token)
				},
				|act| self.count(Self::SENT, Self::title(act)),
			)
			.await
	}

	/// A draft is kept and sends nothing, and is sent once.
	async fn drafts(&self) -> Result {
		let Self { checks, handle, .. } = self;
		let has = handle.supports(MailAbility::Drafts);
		let title = Self::title(checks.next_act());
		let mail = self.full(&title);
		let token = CallToken::mint();
		let draft = checks
			.ability(
				"create draft",
				has,
				handle.create_draft(mail.clone(), token.clone()),
			)
			.await?;
		let Some(draft) = draft else {
			let draft = DraftId::parse("none")?;
			checks
				.ability("send draft", has, handle.send_draft(draft, token))
				.await?;
			return OK;
		};
		// 1. as it was written, and sent to nobody
		let message_id = mail.message_id(&token)?;
		self.expect_kept("create draft", Self::DRAFTS, &message_id, &mail)
			.await?;
		let sent = self.count(Self::SENT, title.clone()).await?;
		self.expect("create draft", "draft unsent", sent == 0)?;
		// 2. sent, and a draft no more
		let sends = handle.supports(MailAbility::Send);
		let sent = checks
			.ability(
				"send draft",
				sends,
				handle.send_draft(draft, CallToken::mint()),
			)
			.await?;
		if let Some(sent) = sent {
			self.expect_kept("send draft", Self::SENT, &sent, &mail)
				.await?;
			let left = self.count(Self::DRAFTS, title).await?;
			self.expect("send draft", "draft's removal", left == 0)?;
		}
		// 3. each once
		checks
			.act(
				"create draft",
				false,
				|act, token| {
					handle.create_draft(self.outgoing(&Self::title(act)), token)
				},
				|act| self.count(Self::DRAFTS, Self::title(act)),
			)
			.await?;
		if !sends {
			return OK;
		}
		// made beforehand, so that no fault is spent on making one
		let first = checks.next_act() + 1;
		let mut ready = Vec::with_capacity(Self::DRAFTS_READY);
		for act in first..first + Self::DRAFTS_READY {
			let mail = self.outgoing(&Self::title(act));
			let draft = handle.create_draft(mail, CallToken::mint()).await;
			ready.push(checks.ok("create draft", draft)?);
		}
		let ready = &ready;
		checks
			.act(
				"send draft",
				false,
				|act, token| match ready.get(act - first) {
					Some(draft) => handle.send_draft(draft.clone(), token),
					None => Box::pin(async {
						bevybail!("the suite made too few drafts ready")
					}),
				},
				|act| self.count(Self::SENT, Self::title(act)),
			)
			.await
	}

	/// A mail leaves one folder for another, and never goes through one that is
	/// the product's alone to fill.
	async fn moves(&self) -> Result {
		let Self {
			checks,
			handle,
			ids,
			mock,
		} = self;
		let Some(mut id) = ids.inbox.first().cloned() else {
			bevybail!("the inbox of the mock holds no mail");
		};
		let marks = |state: &MailState| (state.read, state.flagged);
		let before = marks(&self.read("read", &id).await?.state);
		// 1. there and back, the archive where there is one
		let own = FolderRef::Id(ids.folder.clone());
		let mut stops = vec![Self::INBOX, own, Self::TRASH, Self::INBOX];
		let folders = checks.ok("folders", handle.folders().await)?;
		if folders
			.iter()
			.any(|folder| folder.role == Some(FolderRole::Archive))
		{
			stops.extend([Self::ARCHIVE, Self::INBOX]);
		}
		for stop in stops.windows(2) {
			let (from, to) = (stop[0].clone(), stop[1].clone());
			let moved = handle.move_to(id, from.clone(), to.clone()).await;
			id = checks.ok("move", moved)?;
			let what = format!("move` from `{from}` to `{to}");
			let is_there = self.is_in(&to, &id).await?;
			self.expect(&what, "mail where it went", is_there)?;
			let is_left = !self.is_in(&from, &id).await?;
			self.expect(&what, "absence where it was", is_left)?;
			let state = self.read("read", &id).await?.state;
			self.expect(&what, "marks", marks(&state) == before)?;
			let place = folders.iter().find(|folder| match &to {
				FolderRef::Id(id) => folder.id == *id,
				FolderRef::Role(role) => folder.role.as_ref() == Some(role),
			});
			let is_said =
				place.is_some_and(|place| state.folders.contains(&place.id));
			self.expect(&what, "folder on the mail", is_said)?;
		}
		// 2. refused before anything is asked
		let asked = mock.calls().len();
		for hands_off in [Self::SENT, Self::DRAFTS] {
			for (from, to) in [
				(Self::INBOX, hands_off.clone()),
				(hands_off.clone(), Self::INBOX),
			] {
				let what = format!("move` from `{from}` to `{to}");
				let is_refused = handle
					.move_to(id.clone(), from, to)
					.await
					.is_err_and(|err| {
						matches!(
							err.downcast_ref::<MailError>(),
							Some(MailError::NoFolder { .. })
						)
					});
				self.expect(&what, "refusal, `NoFolder`", is_refused)?;
			}
		}
		let is_unasked = mock.calls().len() == asked;
		self.expect("move", "refusal before asking", is_unasked)
	}

	// ---- what the checks are made of ----

	/// The subject of the act of this number, unlike any the mock holds.
	fn title(act: usize) -> String { format!("Conformance mail {act}") }

	/// A mail with nothing but a subject and a line.
	fn outgoing(&self, subject: &str) -> OutgoingMail {
		OutgoingMail {
			from: self.ids.address.clone(),
			to: vec![MailAddress {
				name: Some("Wren Ash".into()),
				address: "wren@example.com".into(),
			}],
			cc: Vec::new(),
			bcc: Vec::new(),
			subject: subject.into(),
			text: "The kettle is on.".into(),
			html: None,
			attachments: Vec::new(),
			reply: None,
		}
	}

	/// A mail with everything one may have.
	fn full(&self, subject: &str) -> OutgoingMail {
		OutgoingMail {
			cc: vec![MailAddress::new("robin@example.com")],
			bcc: vec![MailAddress::new("finch@example.com")],
			html: Some("<p>The kettle is on.</p>".into()),
			attachments: vec![MailAttachment {
				filename: Some("tea.txt".into()),
				content_id: None,
				media: MediaBytes::new_text("one cup ☕"),
			}],
			..self.outgoing(subject)
		}
	}

	/// Every mail meeting `search`, over all its pages.
	async fn list(&self, search: MailSearch) -> Result<Vec<MailSummary>> {
		self.checks
			.listing("list", |page| self.handle.list(search.clone(), page))
			.await
	}

	async fn read(&self, what: &str, id: &MailId) -> Result<Mail> {
		match self.checks.ok(what, self.handle.read(id.clone()).await)? {
			Some(mail) => mail.xok(),
			None => bevybail!("`{what}` finds no mail `{id}`"),
		}
	}

	async fn is_in(&self, folder: &FolderRef, id: &MailId) -> Result<bool> {
		self.list(MailSearch {
			folder: Some(folder.clone()),
			..default()
		})
		.await?
		.iter()
		.any(|mail| mail.state.id == *id)
		.xok()
	}

	/// How many mails of `folder` have this subject.
	fn count(&self, folder: FolderRef, subject: String) -> Reply<usize> {
		let handle = self.handle.clone();
		let search = MailSearch {
			folder: Some(folder),
			subject: Some(subject.as_str().into()),
			..default()
		};
		Box::pin(async move {
			let mut mails = Box::pin(Paged::stream(move |page| {
				handle.list(search.clone(), page)
			}));
			let mut count = 0;
			while let Some(mail) = mails.next().await {
				// words are matched as the product matches them
				if mail?.subject == subject {
					count += 1;
				}
			}
			count.xok()
		})
	}

	/// The mail found in `folder` by `message_id` reads as `written`.
	async fn expect_kept(
		&self,
		what: &str,
		folder: FolderRef,
		message_id: &MailMessageId,
		written: &OutgoingMail,
	) -> Result {
		let found = self.handle.find(folder, message_id.clone()).await;
		let Some(id) = self.checks.ok("find", found)? else {
			bevybail!("`{what}` answered a mail that `find` does not");
		};
		let mail = self.read("read", &id).await?;
		let text = |text: &Option<String>| {
			text.as_deref().map(str::trim).map(ToString::to_string)
		};
		let files = |files: &[MailAttachment]| {
			files
				.iter()
				.map(|file| {
					(file.filename.clone(), file.media.bytes().to_vec())
				})
				.collect::<Vec<_>>()
		};
		for (field, holds) in [
			("`Message-ID`", mail.message_id.as_ref() == Some(message_id)),
			("sender", mail.from == [written.from.clone()]),
			("recipients", mail.to == written.to),
			("copies", mail.cc == written.cc),
			("subject", mail.subject == written.subject),
			(
				"text",
				text(&mail.text) == text(&Some(written.text.clone())),
			),
			("html", text(&mail.html) == text(&written.html)),
			(
				"files",
				files(&mail.attachments) == files(&written.attachments),
			),
		] {
			self.expect(what, field, holds)?;
		}
		OK
	}

	/// The ids of those that `fit`, in the order listed.
	fn ids_where(
		mails: &[MailSummary],
		fits: impl Fn(&MailSummary) -> bool,
	) -> Vec<MailId> {
		mails
			.iter()
			.filter(|mail| fits(mail))
			.map(|mail| mail.state.id.clone())
			.collect()
	}

	/// `mails` are those of `ids`, in their order.
	fn expect_mails(
		&self,
		what: &str,
		mails: &[MailSummary],
		ids: &[MailId],
	) -> Result {
		let found = Self::ids_where(mails, |_| true);
		match found == ids {
			true => OK,
			false => bevybail!(
				"`{what}` listed {found:?}, where its mock holds {ids:?}"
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
