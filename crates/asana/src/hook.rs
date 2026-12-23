//! [`AsanaHook`], what Asana posts as something happens in a project.
use crate::client::*;
use crate::feed::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;
use std::sync::Arc;

/// A [webhook](https://developers.asana.com/docs/webhooks-guide) on each
/// project watched, which wakes its feed: an event has no id, so one read here
/// and again by a poll could not be told to be the same.
#[derive(Clone)]
pub(crate) struct AsanaHook {
	pub client: AsanaClient,
	/// The projects watched.
	pub boards: Vec<SmolStr>,
}

/// Proves a delivery by the key of the project its address names, Asana making
/// one for each webhook.
struct ProjectKeys {
	/// The secret each key is named after.
	minted: StoredSecret,
	boards: Vec<SmolStr>,
}

#[derive(Deserialize)]
struct Delivery {
	events: Vec<Json>,
}

/// What making a webhook answers, the one time its key is told.
#[derive(Deserialize)]
struct Made {
	#[serde(rename = "X-Hook-Secret")]
	secret: String,
}

impl ProjectKeys {
	/// Where the key of `board` is kept.
	fn key(minted: &StoredSecret, board: &str) -> StoredSecret {
		let name = format!("{}-{board}", minted.secret());
		StoredSecret::new(minted.store().clone(), SecretRef::new(name))
	}
}

impl HookVerifier for ProjectKeys {
	/// `X-Hook-Signature`, over the body and no time. A handshake is taken
	/// unsigned, nothing being done for one but to say it back.
	fn verify(
		&self,
		parts: RequestParts,
		body: Bytes,
		arrived: Timestamp,
	) -> Reply<bool> {
		let board = parts
			.url()
			.params()
			.get(AsanaHook::PROJECT)
			.and_then(|named| self.boards.iter().find(|board| *board == named))
			.map(|board| Self::key(&self.minted, board));
		Box::pin(async move {
			if AsanaHook::handshake(&parts).is_some() {
				return true.xok();
			}
			let Some(key) = board else {
				return false.xok();
			};
			if key.get().await?.is_none() {
				return false.xok();
			}
			let trust = HookProof::Signed(HookSignature {
				secret: key,
				algorithm: HookAlgorithm::HmacSha256,
				encoding: HookEncoding::Hex,
				signature: HookField::header("x-hook-signature"),
				timestamp: None,
				covers: vec![HookPiece::Body],
			})
			.check(&parts, &body, "", arrived)
			.await?;
			(trust == HookTrust::Proven).xok()
		})
	}
}

impl AsanaHook {
	/// The header a key is told and said back in.
	const HANDSHAKE: &'static str = "x-hook-secret";
	/// What an address names its project by, since a delivery does not say
	/// which webhook it is of.
	const PROJECT: &'static str = "project";

	/// The key a handshake asks to have said back.
	fn handshake(parts: &RequestParts) -> Option<&str> {
		parts.headers.first_raw(Self::HANDSHAKE)
	}

	/// Where the webhook of `board` posts, "the full URL" being used
	/// "including parameters".
	fn target(url: &Url, board: &str) -> String {
		format!("{url}?{}={board}", Self::PROJECT)
	}

	/// Remove the webhooks of `board` at `target` and no other.
	async fn remove(&self, board: &str, target: &str) -> Result {
		let workspace = self.client.workspace_of(board).await?;
		let webhooks = self
			.client
			.all::<WireWebhook>("list webhooks", || {
				Request::get("webhooks")
					.with_param("workspace", &workspace)
					.with_param("resource", board)
					.with_param("opt_fields", "target")
			})
			.await?;
		for webhook in webhooks
			.into_iter()
			.filter(|webhook| webhook.target == target)
		{
			let request = Request::delete(format!("webhooks/{}", webhook.gid));
			let answer = self
				.client
				.api
				.send("remove webhook", request, Resend::Safe)
				.await;
			// one gone already is as asked
			AsanaClient::found(answer)?;
		}
		OK
	}

	/// A webhook of `board` at `target`, its key kept, in place of any there
	/// was, since the key is told only as it is made.
	async fn replace(
		&self,
		board: &str,
		target: &str,
		minted: &StoredSecret,
	) -> Result {
		self.remove(board, target).await?;
		let filters = ["added", "changed", "removed", "deleted", "undeleted"]
			.map(|action| json!({ "resource_type": "task", "action": action }));
		let request =
			Request::post("webhooks").with_json_body(&json!({ "data": {
				"resource": board,
				"target": target,
				"filters": filters,
			} }))?;
		let made = self
			.client
			.api
			.send("add webhook", request, Resend::Once {
				look: "register it again, which replaces it",
			})
			.await?
			.json::<Made>()?;
		let key = ProjectKeys::key(minted, board);
		key.store()
			.overwrite(
				key.secret(),
				&made.secret,
				Some("signs what Asana posts of one project"),
				None,
			)
			.await
	}
}

impl ProductProvider for AsanaHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for AsanaHook {
	fn resources(&self) -> Vec<SmolStr> { vec![AsanaEvents::RESOURCE.into()] }

	fn proof(&self, minted: StoredSecret) -> HookProof {
		HookProof::Checked(Arc::new(ProjectKeys {
			minted,
			boards: self.boards.clone(),
		}))
	}

	fn read(&self, parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		Box::pin(async move {
			if let Some(key) = Self::handshake(&parts) {
				return Response::ok()
					.with_header(Self::HANDSHAKE, key)
					.xmap(HookDelivery::Answer)
					.xok();
			}
			// none at all every eight hours, to see that somebody is here
			let events = serde_json::from_slice::<Delivery>(&body)?.events;
			match events.iter().any(AsanaEvents::is_of_task) {
				true => HookDelivery::Wake,
				false => HookDelivery::Changes(default()),
			}
			.xok()
		})
	}

	/// One on each project. Asana asks `url` for the handshake before it
	/// answers, so it must be served by now.
	fn register(
		&self,
		url: Url,
		minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let this = self.clone();
		Box::pin(async move {
			for board in &this.boards {
				let target = Self::target(&url, board);
				this.replace(board, &target, &minted).await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let this = self.clone();
		Box::pin(async move {
			for board in &this.boards {
				this.remove(board, &Self::target(&url, board)).await?;
			}
			OK
		})
	}
}
