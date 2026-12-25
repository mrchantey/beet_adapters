//! The mail contract's routes.
//!
//! An agent is best given the reads, `mail/draft` and `mail/send-draft`, so a
//! person consents to a text they can open.
use crate::prelude::*;
// named, since beet's prelude holds others
use crate::prelude::Mail;
use crate::prelude::MailAddress;
use beet::prelude::*;

/// The mailbox's folders, parents before children.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailFolders(
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let folders = MailClient::of(&cx.caller).await?.folders().await?;
	MediaBytes::serialize(MediaType::Json, &folders)
}

/// What [`MailList`] reads as its JSON body, an address being in no log.
#[derive(Debug, Default, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MailListInput {
	/// The inbox by default.
	pub search: MailSearch,
	pub page: Option<PageCursor>,
}

/// The mails meeting every condition, newest first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailList(cx: ActionContext<MailListInput>) -> Result<MediaBytes> {
	let mails = MailClient::of(&cx.caller)
		.await?
		.list(cx.input.search, cx.input.page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &mails)
}

/// One whole mail, its attachments named and not read, `null` where it is gone.
/// Does not mark it read.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailRead(
	/// The mail's id.
	#[param(path)]
	id: SmolStr,
	/// Its html too, untrusted markup.
	#[param]
	html: bool,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let mail = MailClient::of(&cx.caller)
		.await?
		.read(MailId::parse(&id)?)
		.await?
		.map(|mail| MailAnswer::new(mail, html));
	MediaBytes::serialize(MediaType::Json, &mail)
}

/// The file at one place among a mail's attachments.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailReadAttachment(
	/// The mail's id.
	#[param(path)]
	id: SmolStr,
	/// Its place in what `mail/read` lists, from 0.
	#[param(path)]
	index: u32,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let mail = MailClient::of(&cx.caller)
		.await?
		.read(MailId::parse(&id)?)
		.await?
		.ok_or_else(|| bevyhow!("there is no mail `{id}`"))?;
	let count = mail.attachments.len();
	mail.attachments
		.into_iter()
		.nth(index as usize)
		.map(|attachment| attachment.media)
		.ok_or_else(|| {
			bevyhow!(
				"the mail `{id}` has {count} attachments, and none at {index}"
			)
		})
}

/// The mails of one mail thread, oldest first.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailReadThread(
	/// The mail thread's id.
	#[param(path)]
	thread: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let mails = MailClient::of(&cx.caller)
		.await?
		.thread(MailThreadId::parse(&thread)?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &mails)
}

/// Mark a mail read or flagged, or take the mark off.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailSetMark(
	/// The mail's id.
	#[param(path)]
	id: SmolStr,
	/// `read` or `flagged`.
	#[param]
	mark: SmolStr,
	/// Take the mark off.
	#[param]
	off: bool,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	MailClient::of(&cx.caller)
		.await?
		.mark(MailId::parse(&id)?, mark.parse()?, !off)
		.await?;
	MediaBytes::serialize(MediaType::Json, &())
}

/// Move a mail to another folder, answering the id it has from now on.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailMove(
	/// The mail's id.
	#[param(path)]
	id: SmolStr,
	/// The folder it leaves, ie `inbox` or `id:Label_7`.
	#[param]
	from: SmolStr,
	/// The folder it goes into, ie `archive`.
	#[param]
	to: SmolStr,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let id = MailClient::of(&cx.caller)
		.await?
		.move_to(MailId::parse(&id)?, from.parse()?, to.parse()?)
		.await?;
	MediaBytes::serialize(MediaType::Json, &id)
}

/// An [`OutgoingMail`] as a JSON body names it.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutgoingMailArgument {
	pub from: MailAddress,
	/// Whoever a reply answers, where left out.
	#[serde(default)]
	pub to: Vec<MailAddress>,
	#[serde(default)]
	pub cc: Vec<MailAddress>,
	#[serde(default)]
	pub bcc: Vec<MailAddress>,
	/// Only a reply may leave it out, keeping its thread's.
	#[serde(default)]
	pub subject: Option<String>,
	pub text: String,
	#[serde(default)]
	pub html: Option<String>,
	#[serde(default)]
	pub attachments: Vec<FileArgument>,
	/// The mail this answers.
	#[serde(default)]
	pub reply: Option<MailId>,
}

/// What [`MailDraft`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailDraftInput {
	pub mail: OutgoingMailArgument,
	/// Names this act, so asking again drafts once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Keep a mail as a draft, sending nothing.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailDraft(
	cx: ActionContext<MailDraftInput>,
) -> Result<MediaBytes> {
	let client = MailClient::of(&cx.caller).await?;
	let token = cx
		.input
		.token
		.map(CallToken::new)
		.unwrap_or_else(CallToken::mint);
	let mail = cx.input.mail.read(&client, &cx.caller).await?;
	let draft = client.create_draft(mail, token).await?;
	MediaBytes::serialize(MediaType::Json, &draft)
}

/// What [`MailSend`] reads as its JSON body.
#[derive(Debug, Clone, PartialEq, Reflect, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MailSendInput {
	pub mail: OutgoingMailArgument,
	/// Names this act, so asking again sends once. Minted where left out.
	#[serde(default)]
	pub token: Option<SmolStr>,
}

/// Send a mail, which nobody can take back.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailSend(cx: ActionContext<MailSendInput>) -> Result<MediaBytes> {
	let client = MailClient::of(&cx.caller).await?;
	let token = cx
		.input
		.token
		.map(CallToken::new)
		.unwrap_or_else(CallToken::mint);
	let mail = cx.input.mail.read(&client, &cx.caller).await?;
	let sent = client.send(mail, token).await?;
	MediaBytes::serialize(MediaType::Json, &sent)
}

/// Whom a call would mail and about what, a reply's looked up, for whoever is
/// asked to consent to it.
pub(super) async fn describe_mail(
	cx: ActionContext<Request>,
) -> Result<String> {
	let mut input = cx.input.body.into_json::<MailSendInput>().await?;
	// files by name alone, their bytes read only to be sent
	let files = core::mem::take(&mut input.mail.attachments)
		.iter()
		.map(|file| file.name().unwrap_or_else(|| "a file".into()))
		.collect::<Vec<_>>();
	let client = MailClient::of(&cx.caller).await?;
	let mail = input.mail.read(&client, &cx.caller).await?;
	let mut line = format!("`{}`", mail.subject);
	for (role, addresses) in [
		("to", &mail.to),
		("copied to", &mail.cc),
		("blind copied to", &mail.bcc),
	] {
		if !addresses.is_empty() {
			let addresses = addresses
				.iter()
				.map(ToString::to_string)
				.collect::<Vec<_>>();
			line.push_str(&format!(", {role} {}", addresses.join(", ")));
		}
	}
	if !files.is_empty() {
		line.push_str(&format!(", with {}", files.join(", ")));
	}
	line.xok()
}

/// Send a draft as it now stands, a person's edits included.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn MailSendDraft(
	/// The draft's id.
	#[param(path)]
	draft: SmolStr,
	/// Names this act, so asking again sends once. Minted where left out.
	#[param]
	token: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let token = token.map(CallToken::new).unwrap_or_else(CallToken::mint);
	let sent = MailClient::of(&cx.caller)
		.await?
		.send_draft(DraftId::parse(&draft)?, token)
		.await?;
	MediaBytes::serialize(MediaType::Json, &sent)
}

impl OutgoingMailArgument {
	/// The mail it names, its files read and the mail it answers looked up.
	async fn read(
		self,
		client: &MailClient,
		caller: &AsyncEntity,
	) -> Result<OutgoingMail> {
		let mut attachments = Vec::with_capacity(self.attachments.len());
		for file in &self.attachments {
			attachments.push(MailAttachment {
				filename: file.name(),
				content_id: None,
				media: file.read(caller).await?,
			});
		}
		let answered = match self.reply {
			Some(id) => {
				let mail = client.read(id.clone()).await?.ok_or_else(|| {
					bevyhow!("there is no mail `{id}` to reply to")
				})?;
				Some(OutgoingMail::reply_to(&mail, self.from.clone(), ""))
			}
			None => None,
		};
		let (to, subject, reply) = match answered {
			Some(mail) => (mail.to, Some(mail.subject), mail.reply),
			None => (Vec::new(), None, None),
		};
		let mail = OutgoingMail {
			from: self.from,
			to: match self.to.is_empty() {
				true => to,
				false => self.to,
			},
			cc: self.cc,
			bcc: self.bcc,
			subject: self.subject.or(subject).ok_or_else(|| {
				bevyhow!("a mail that is no reply needs a `subject`")
			})?,
			text: self.text,
			html: self.html,
			attachments,
			reply,
		};
		if mail.to.is_empty() && mail.cc.is_empty() && mail.bcc.is_empty() {
			bevybail!("a mail needs somebody in `to`, `cc` or `bcc`");
		}
		mail.xok()
	}
}

/// A [`Mail`] as JSON, which holds no file's bytes.
#[derive(Serialize)]
struct MailAnswer {
	state: MailState,
	message_id: Option<MailMessageId>,
	references: Vec<MailMessageId>,
	from: Vec<MailAddress>,
	reply_to: Vec<MailAddress>,
	to: Vec<MailAddress>,
	cc: Vec<MailAddress>,
	subject: String,
	date: Option<Timestamp>,
	text: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	html: Option<String>,
	attachments: Vec<MailAttachmentAnswer>,
}

/// One of a [`MailAnswer`]'s attachments, read by `mail/attachment`.
#[derive(Serialize)]
struct MailAttachmentAnswer {
	index: usize,
	filename: Option<SmolStr>,
	media_type: MediaType,
	size: usize,
}

impl MailAnswer {
	fn new(mail: Mail, html: bool) -> Self {
		Self {
			state: mail.state,
			message_id: mail.message_id,
			references: mail.references,
			from: mail.from,
			reply_to: mail.reply_to,
			to: mail.to,
			cc: mail.cc,
			subject: mail.subject,
			date: mail.date,
			text: mail.text,
			html: mail.html.filter(|_| html),
			attachments: mail
				.attachments
				.into_iter()
				.enumerate()
				.map(|(index, file)| MailAttachmentAnswer {
					index,
					filename: file.filename,
					media_type: file.media.media_type().clone(),
					size: file.media.bytes().len(),
				})
				.collect(),
		}
	}
}
