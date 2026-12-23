//! [`ImapApi`], a mailbox asked in jobs.
use crate::command::*;
use crate::folder::*;
use crate::ids::*;
use crate::reply::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// What a mail and its feed ask through, remembering what cannot change.
#[derive(Clone)]
pub(crate) struct ImapApi {
	client: ApiClient,
	memory: Arc<Mutex<ImapMemory>>,
}

#[derive(Default)]
struct ImapMemory {
	capabilities: Option<Vec<SmolStr>>,
	folders: Option<(Instant, Vec<ImapFolder>)>,
	mails: HashMap<Bytes, KnownMails>,
}

/// What a folder's mails were told to be, a uid being of one mail forever
/// while its folder keeps its `UIDVALIDITY`.
#[derive(Default, Clone)]
struct KnownMails {
	validity: u32,
	mails: BTreeMap<u32, KnownMail>,
}

#[derive(Debug, Clone)]
pub(crate) struct KnownMail {
	pub received: Timestamp,
	/// Asked for only where one mail may be found twice.
	pub message_id: Option<Option<MailMessageId>>,
}

impl ImapApi {
	/// How long the folders are taken to be as they were.
	const FOLDERS_KEPT: Duration = Duration::from_secs(60);

	pub fn new(client: ApiClient) -> Self {
		Self {
			client,
			memory: default(),
		}
	}

	/// Run `job`, whose answer reads.
	///
	/// # Errors
	/// Errors with an [`ApiError`], one whose outcome is unknown where `job`
	/// may have been done and its answer is no IMAP.
	pub async fn run(
		&self,
		action: &'static str,
		job: ImapJob,
		resend: Resend,
	) -> Result<ImapReply> {
		let response =
			self.client.send(action, job.into_request(), resend).await?;
		ImapReply::parse(&response.body).ok_or_else(|| {
			unread(self.client.product(), action, resend, "IMAP")
		})
	}

	pub async fn read(
		&self,
		action: &'static str,
		job: ImapJob,
	) -> Result<ImapReply> {
		self.run(action, job, Resend::Safe).await
	}

	/// Whether the server says it can do this, ie `MOVE`.
	pub async fn can(&self, capability: &str) -> Result<bool> {
		let known = self.memory().capabilities.clone();
		let known = match known {
			Some(known) => known,
			None => {
				let job = ImapJob::new(ImapCommand::new("CAPABILITY"));
				let known =
					self.read("read capabilities", job).await?.capabilities();
				self.memory().capabilities = Some(known.clone());
				known
			}
		};
		// the second version of IMAP4 has taken in what the first added, of
		// `SPECIAL-USE` the attributes alone and not what `LIST` may be asked
		// (https://www.rfc-editor.org/rfc/rfc9051.html#appendix-E)
		let is_in_rev2 = matches!(
			capability,
			"IDLE" | "MOVE" | "UIDPLUS" | "LIST-EXTENDED"
		);
		known
			.iter()
			.any(|known| {
				known == capability || is_in_rev2 && known == "IMAP4REV2"
			})
			.xok()
	}

	/// Every folder that holds mail, asked for now.
	pub async fn folders(&self) -> Result<Vec<ImapFolder>> {
		let list = ImapCommand::new("LIST").string("").string("*");
		// said only where it is asked for by some
		let list = match self.can("SPECIAL-USE").await?
			&& self.can("LIST-EXTENDED").await?
		{
			true => list.word("RETURN (SPECIAL-USE)"),
			false => list,
		};
		let reply = self.read("list folders", ImapJob::new(list)).await?;
		let folders = ImapFolder::all(reply.listed());
		self.memory().folders = Some((Instant::now(), folders.clone()));
		folders.xok()
	}

	/// As they were a moment ago.
	pub async fn known_folders(&self) -> Result<Vec<ImapFolder>> {
		let known = self.memory().folders.clone();
		match known {
			Some((asked, folders)) if asked.elapsed() < Self::FOLDERS_KEPT => {
				folders.xok()
			}
			_ => self.folders().await,
		}
	}

	/// The folder `place` names.
	///
	/// # Errors
	/// Errors with [`MailError::NoFolder`] where none has its role.
	pub async fn folder(&self, place: &FolderRef) -> Result<ImapFolder> {
		let find = |folders: Vec<ImapFolder>| {
			folders.into_iter().find(|folder| match place {
				FolderRef::Role(role) => folder.role.as_ref() == Some(role),
				FolderRef::Id(id) => folder.id() == *id,
			})
		};
		if let Some(folder) = find(self.known_folders().await?) {
			return folder.xok();
		}
		// made since
		if let Some(folder) = find(self.folders().await?) {
			return folder.xok();
		}
		match place {
			FolderRef::Role(role) => {
				Err(MailError::NoFolder { role: role.clone() }.into())
			}
			FolderRef::Id(id) => Err(self.missing(
				"find folder",
				format!("the mailbox has no folder `{id}`"),
			)),
		}
	}

	/// The uids of what `criteria` finds in `folder`, and what they are valid
	/// under.
	pub async fn search(
		&self,
		folder: &[u8],
		criteria: ImapCommand,
	) -> Result<(u32, Vec<u32>)> {
		let job = ImapJob::examine(folder).and(criteria);
		let reply = self.read("search", job).await?;
		(self.validity("search", &reply)?, reply.found()).xok()
	}

	/// When each of `uids` arrived, and their `Message-ID` where it is asked
	/// for. One gone since is left out.
	pub async fn known_mails(
		&self,
		folder: &Bytes,
		validity: u32,
		uids: &[u32],
		with_message_id: bool,
	) -> Result<BTreeMap<u32, KnownMail>> {
		// 1. those not known
		let known = {
			let mut memory = self.memory();
			let known = memory.mails.entry(folder.clone()).or_default();
			if known.validity != validity {
				*known = KnownMails {
					validity,
					..default()
				};
			}
			uids.iter()
				.filter_map(|uid| Some((*uid, known.mails.get(uid)?.clone())))
				.filter(|(_, mail)| {
					!with_message_id || mail.message_id.is_some()
				})
				.collect::<BTreeMap<_, _>>()
		};
		let unknown =
			uids.iter().copied().filter(|uid| !known.contains_key(uid));
		let sets = UidSet::new(unknown).split();
		if sets.is_empty() {
			return known.xok();
		}
		// 2. asked for
		let items = match with_message_id {
			true => "(UID INTERNALDATE BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
			false => "(UID INTERNALDATE)",
		};
		let job =
			sets.into_iter().fold(ImapJob::examine(folder), |job, set| {
				job.and(ImapCommand::new("UID FETCH").word(set).word(items))
			});
		let reply = self.read("read dates", job).await?;
		let mut found = known;
		if self.validity("read dates", &reply)? != validity {
			// none is what it was
			return BTreeMap::new().xok();
		}
		for mail in reply.fetched() {
			let Some(received) = mail.received else {
				continue;
			};
			let message_id = with_message_id.then(|| {
				mail.body
					.as_deref()
					.map(crate::headers::MailHeaders::parse)
					.and_then(|headers| headers.message_id())
			});
			found.insert(mail.uid, KnownMail {
				received,
				message_id,
			});
		}
		// 3. and remembered
		if let Some(known) = self.memory().mails.get_mut(folder)
			&& known.validity == validity
		{
			known.mails.extend(found.clone());
		}
		found.xok()
	}

	/// The `UIDVALIDITY` of the folder a job opened.
	pub fn validity(
		&self,
		action: &'static str,
		reply: &ImapReply,
	) -> Result<u32> {
		reply.number("UIDVALIDITY").ok_or_else(|| {
			self.error(
				action,
				ApiFailureKind::Invalid,
				"the server does not number its mails for good",
			)
		})
	}

	/// The error of what is not there.
	pub fn missing(
		&self,
		action: &'static str,
		message: impl Into<String>,
	) -> BevyError {
		self.error(action, ApiFailureKind::NotFound, message)
	}

	pub fn missing_mail(
		&self,
		action: &'static str,
		place: &MailPlace,
	) -> BevyError {
		self.missing(action, format!("the mailbox has no mail `{place}`"))
	}

	fn error(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: self.client.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	fn memory(&self) -> MutexGuard<'_, ImapMemory> {
		self.memory.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

/// The error of an answer that is not of its `protocol`, never quoting it.
pub(crate) fn unread(
	product: &str,
	action: &str,
	resend: Resend,
	protocol: &str,
) -> BevyError {
	let failure = match resend {
		Resend::Once { look } => ApiFailure::new(
			ApiFailureKind::OutcomeUnknown,
			format!("it was sent, and the answer is no {protocol}: {look}"),
		),
		_ => ApiFailure::new(
			ApiFailureKind::Invalid,
			format!("the answer is no {protocol}"),
		),
	};
	ApiError {
		product: product.into(),
		action: action.into(),
		failure,
	}
	.into()
}
