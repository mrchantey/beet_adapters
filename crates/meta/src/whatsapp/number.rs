//! [`WhatsAppNumber`], one business phone number.
use super::product::*;
use super::types::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// A number's clients and what was heard at it, shared by the handle and the
/// hook of its tag.
///
/// A thread goes by the id a person has for this business, else by their phone
/// number, or by `group` and the id of a group.
#[derive(Clone)]
pub(super) struct WhatsAppNumber {
	pub graph: ApiClient,
	pub files: LinkedFiles,
	/// Meta's id for it.
	pub id: SmolStr,
	/// The account's name.
	account: SmolStr,
	/// The last message heard in each thread this run, which typing is shown
	/// against.
	heard: Arc<Mutex<HashMap<VendorThreadId, VendorPostId>>>,
}

impl WhatsAppNumber {
	/// What a group's thread begins with.
	const GROUP: &'static str = "group";
	/// Where a file is, by each page's sample, ie
	/// [Image messages webhook reference](https://developers.facebook.com/documentation/business-messaging/whatsapp/webhooks/reference/messages/image).
	const FILES: &'static str = "fbsbx.com";

	pub fn new(mount: &ProductMount, id: &SmolStr) -> Result<Self> {
		Self {
			graph: mount.api(
				Url::parse(MetaAccount::BASE)?,
				Audience::Account,
				MetaReader,
			)?,
			files: LinkedFiles::keyed(
				mount,
				Self::FILES,
				&mount.vendor::<MetaAccount>()?.secret,
				KeyPlacement::Bearer,
			)?,
			id: id.clone(),
			account: mount.account()?.name().into(),
			heard: default(),
		}
		.xok()
	}

	pub fn describe(&self) -> String {
		format!("{} `{}`", WhatsApp::ID, self.account)
	}

	pub fn path(&self, edge: &str) -> String { format!("{}/{edge}", self.id) }

	pub fn last_heard(&self, thread: &VendorThreadId) -> Option<VendorPostId> {
		self.heard
			.lock()
			.unwrap_or_else(PoisonError::into_inner)
			.get(thread)
			.cloned()
	}

	/// The number itself
	/// ([Phone numbers](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-phone-numbers/phone-numbers)).
	pub async fn me(&self) -> Result<ThreadActor> {
		#[derive(Deserialize)]
		struct Answer {
			id: SmolStr,
			verified_name: Option<SmolStr>,
		}
		let request = Request::get(self.id.as_str())
			.with_param("fields", "id,verified_name");
		let answer = self
			.graph
			.send("get phone number", request, Resend::Safe)
			.await?
			.json::<Answer>()?;
		Self::actor(
			&answer.id,
			answer.verified_name.as_deref().unwrap_or_default(),
			ThreadActorKind::Agent,
		)
	}

	fn actor(
		id: &str,
		name: &str,
		kind: ThreadActorKind,
	) -> Result<ThreadActor> {
		ThreadActor::new_with_id(VendorActor::id(WhatsApp::ID, id)?, name, kind)
			.xok()
	}

	// ---- threads ----

	/// Who a send to `thread` names. Somebody's id has their country before it,
	/// ie `US.13491208655302741918`, and a phone number is digits
	/// ([Business-scoped user IDs](https://developers.facebook.com/documentation/business-messaging/whatsapp/business-scoped-user-ids)).
	///
	/// A number is sent with its `+`, without which WhatsApp puts the
	/// business's own country code before it
	/// ([Phone number formats](https://developers.facebook.com/documentation/business-messaging/whatsapp/messages/send-messages#whatsapp-user-phone-number-formats)).
	pub fn recipient(thread: &VendorThreadId) -> Result<WhatsAppRecipient> {
		let parts = thread.parts();
		match parts.as_slice() {
			[group, id] if group == Self::GROUP => WhatsAppRecipient {
				recipient_type: "group",
				to: Some(id.clone()),
				recipient: None,
			},
			[person] if person.contains('.') => WhatsAppRecipient {
				recipient_type: "individual",
				to: None,
				recipient: Some(person.clone()),
			},
			[phone] if phone.bytes().all(|byte| byte.is_ascii_digit()) => {
				WhatsAppRecipient {
					recipient_type: "individual",
					to: Some(format!("+{phone}").into()),
					recipient: None,
				}
			}
			_ => bevybail!("`{thread}` is no thread of WhatsApp"),
		}
		.xok()
	}

	/// Where `message` was said.
	fn thread(message: &WhatsAppMessage, name: &str) -> Result<VendorThread> {
		match &message.group_id {
			Some(group) => VendorThread {
				id: VendorThreadId::from_parts(&[Self::GROUP, group])?,
				name: None,
				kind: VendorThreadKind::Group,
			},
			None => VendorThread {
				id: VendorThreadId::from_parts(&[message.person()?])?,
				name: (!name.is_empty()).then(|| name.into()),
				kind: VendorThreadKind::Direct,
			},
		}
		.xok()
	}

	// ---- what is told ----

	/// What `told` says was said to this number, each message as a change.
	///
	/// One that will not read is a change that says so, and those beside it
	/// are read.
	pub fn changes(&self, told: WhatsAppValue) -> Vec<Change> {
		told.report_failures();
		told.messages
			.iter()
			.filter_map(|message| {
				let id = message
					.get("id")
					.and_then(serde_json::Value::as_str)
					.unwrap_or_default();
				match self.arrival(&told, message) {
					Ok(arrival) => arrival?.into_change(id.into()),
					Err(err) => {
						Change::unread(WhatsApp::POSTS, id, err.to_string())
					}
				}
				.xsome()
			})
			.collect()
	}

	/// `None` for what nobody said, ie a reaction.
	fn arrival(
		&self,
		told: &WhatsAppValue,
		message: &serde_json::Value,
	) -> Result<Option<PostArrival>> {
		let message = WhatsAppMessage::deserialize(message)?;
		// a notice nobody said, which may name nobody who sent it
		if message.kind == "system" {
			return None.xok();
		}
		let person = message.person()?;
		let name = told.name_of(&message);
		let author = Self::actor(person, name, ThreadActorKind::User)?;
		let thread = Self::thread(&message, name)?;
		let event = match message.kind.as_str() {
			"edit" => message.edited()?.post(author)?.map(PostEvent::Edited),
			"revoke" => PostEvent::Deleted {
				author: Some(author.id().clone()),
				post: VendorPostId::parse(
					&message.part(&message.revoke)?.original_message_id,
				)?,
			}
			.xsome(),
			_ => message.post(author)?.map(PostEvent::Posted),
		};
		let Some(event) = event else {
			return None.xok();
		};
		if let PostEvent::Posted(post) = &event {
			self.heard
				.lock()
				.unwrap_or_else(PoisonError::into_inner)
				.insert(thread.id.clone(), post.id.clone());
		}
		PostArrival {
			product: WhatsApp::ID.into(),
			account: self.account.clone(),
			// in a group, what answers the number itself
			addressed: message.group_id.is_none() || told.answers(&message),
			thread,
			event,
		}
		.xsome()
		.xok()
	}
}
