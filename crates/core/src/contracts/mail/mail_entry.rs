//! A mail as a Beet thread takes it.
use crate::prelude::*;
// named, since beet's prelude holds others
use crate::prelude::Mail;
use beet::prelude::*;

impl Mail {
	/// Who wrote it and what it says, as a Beet thread takes them. `From` is
	/// what the sender claims and proves nobody.
	///
	/// # Errors
	/// Errors where the mail names no sender.
	pub fn entry(&self) -> Result<EntryPosts> {
		let sender = self.from.first().ok_or_else(|| {
			bevyhow!("the mail `{}` names no sender", self.state.id)
		})?;
		// one person however their client writes the address
		let address = sender.address.to_lowercase();
		let author = Actor::new_with_id(
			VendorActor::id("mail", &address)?,
			sender
				.name
				.clone()
				.unwrap_or_else(|| address.clone().into()),
			ActorKind::User,
		);
		let text = self
			.text
			.as_deref()
			.map(str::trim)
			.filter(|text| !text.is_empty())
			.map(IntoPost::from);
		let files = self.attachments.iter().map(|file| IntoPost::Bytes {
			media_type: file.media.media_type().clone(),
			bytes: file.media.bytes().to_vec(),
			file_stem: file.filename.as_ref().map(|name| {
				name.rsplit_once('.')
					.map_or(name.as_str(), |(stem, _)| stem)
					.to_string()
			}),
		});
		let origin = |id: &MailMessageId| SmolStr::from(format!("mail/{id}"));
		EntryPosts {
			author,
			posts: text.into_iter().chain(files).collect(),
			origin: self.message_id.as_ref().map(origin),
			reply_to: self.references.last().map(origin),
		}
		.xok()
	}

	/// What a mount names the mail's thread by: its [`MailThreadId`], else a
	/// digest of the `Message-ID` the thread began with, for a mailbox without
	/// [`MailAbility::Threads`].
	fn thread_name(&self) -> SmolStr {
		if let Some(thread) = &self.state.thread {
			return thread.as_str().into();
		}
		let began = self
			.references
			.first()
			.or(self.message_id.as_ref())
			.map(MailMessageId::as_str)
			.unwrap_or(self.state.id.as_str());
		Cid::new(Cid::RAW, began.as_bytes()).to_string().into()
	}
}

/// Reads the mail a change names and gives the thread its posts.
///
/// Spread on a `ThreadRoute` at `changes/mail`. The request goes on carrying
/// the mail's [`EntryPosts`], and its thread as the param `mail_thread`. A mail
/// removed, listed in a resync or gone since is nobody asking, so is answered
/// `204` and goes no further.
#[action]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
#[component(on_add = MiddlewareList::<Request, Response>::on_add::<Self>)]
pub async fn MailEntry(
	cx: ActionContext<(Request, Next<Request, Response>)>,
) -> Result<Response> {
	let world = cx.world();
	let (mut request, next) = cx.take();
	let arrival = ChangeArrival::expect(&request, "changes/mail")?;
	let ChangeEvent::Changed { item } = &arrival.change.event else {
		return Response::from_status(StatusCode::NO_CONTENT).xok();
	};
	let id = MailId::parse(item)?;
	let mail = MailClient::of(&world.entity(arrival.tag))
		.await?
		.read(id)
		.await?;
	let Some(mail) = mail else {
		return Response::from_status(StatusCode::NO_CONTENT).xok();
	};
	request.extensions.insert(mail.entry()?);
	next.call(request.set_param("mail_thread", &mail.thread_name()))
		.await
}

#[cfg(test)]
mod test {
	use super::*;
	use crate::prelude::MailAddress;

	#[beet::test]
	fn an_entry_is_its_senders() {
		let mail = Mail {
			state: MailState {
				id: MailId::parse("m1").unwrap(),
				thread: None,
				folders: Vec::new(),
				received: Timestamp::from_secs(1_800_000_000),
				read: false,
				flagged: false,
			},
			message_id: Some(MailMessageId::parse("b/2@example.com").unwrap()),
			references: vec![MailMessageId::parse("a@example.com").unwrap()],
			from: vec![MailAddress::new("Ann@Example.com")],
			reply_to: Vec::new(),
			to: Vec::new(),
			cc: Vec::new(),
			subject: "Hi".into(),
			date: None,
			text: Some(" Is it ready? ".into()),
			html: None,
			attachments: Vec::new(),
		};
		let entry = mail.entry().unwrap();
		entry
			.author
			.id()
			.xpect_eq(VendorActor::id("mail", "ann@example.com").unwrap());
		entry.posts.len().xpect_eq(1);
		entry
			.reply_to
			.xpect_eq(Some(SmolStr::new("mail/a@example.com")));
		// a mount's path segment, though a `Message-ID` may hold a slash
		mail.thread_name().contains('/').xpect_false();
		Mail {
			from: Vec::new(),
			..mail
		}
		.entry()
		.unwrap_err();
	}
}
