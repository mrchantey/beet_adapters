//! [`TrelloHook`], what Trello posts as something happens on a board.
use crate::client::*;
use crate::feed::*;
use crate::types::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::json;

/// A [webhook](https://developer.atlassian.com/cloud/trello/guides/rest-api/webhooks/)
/// on each board watched. A delivery holds the action itself, so it lands
/// under the id the feed would have given it.
pub(crate) struct TrelloHook {
	pub client: TrelloClient,
	/// The boards watched.
	pub boards: Vec<SmolStr>,
	/// The account's token, which names its webhooks in an address.
	pub token: StoredSecret,
	/// The Power-Up's own secret.
	pub key: StoredSecret,
}

#[derive(Deserialize)]
struct Delivery {
	action: WireAction,
}

impl TrelloHook {
	/// The webhooks of the account at `url` on the boards watched, by
	/// [webhooks of a token](https://developer.atlassian.com/cloud/trello/rest/api-group-tokens/#api-tokens-token-webhooks-get),
	/// the only list there is.
	async fn webhooks_at(
		client: &TrelloClient,
		boards: &[SmolStr],
		token: &StoredSecret,
		url: &str,
	) -> Result<Vec<WireWebhook>> {
		let token = token
			.get()
			.await?
			.ok_or_else(|| bevyhow!("no token at {}", token.describe()))?;
		let request = Request::get(TrelloClient::path(&[
			"tokens",
			token.expose().trim(),
			"webhooks",
		])?);
		client
			.api
			.send("list webhooks", request, Resend::Safe)
			.await?
			.json::<Vec<WireWebhook>>()?
			.into_iter()
			.filter(|webhook| {
				webhook.callback_url == url
					&& boards.contains(&webhook.id_model)
			})
			.collect::<Vec<_>>()
			.xok()
	}
}

impl ProductProvider for TrelloHook {
	fn id(&self) -> &'static str { self.client.id() }
	fn describe(&self) -> String { self.client.describe() }
}

impl ChangeHook for TrelloHook {
	fn resources(&self) -> Vec<SmolStr> { vec![TrelloActions::RESOURCE.into()] }

	/// The body then the address, no time among them.
	fn proof(&self, _minted: StoredSecret) -> HookProof {
		HookProof::Signed(HookSignature {
			secret: self.key.clone(),
			algorithm: HookAlgorithm::HmacSha1,
			encoding: HookEncoding::Base64,
			signature: HookField::header("x-trello-webhook"),
			timestamp: None,
			covers: vec![HookPiece::Body, HookPiece::Url],
		})
	}

	fn read(&self, _parts: RequestParts, body: Bytes) -> Reply<HookDelivery> {
		let boards = self.boards.clone();
		Box::pin(async move {
			let action = serde_json::from_slice::<Delivery>(&body)?.action;
			let board = action
				.data
				.board
				.as_ref()
				.map(|board| &board.id)
				.filter(|board| boards.contains(board));
			let Some(board) = board else {
				return HookDelivery::Changes(default()).xok();
			};
			match TrelloActions::effect(board, &action)? {
				ActionEffect::None => HookDelivery::Changes(default()),
				ActionEffect::Change(change) => {
					HookDelivery::Changes(vec![change])
				}
				ActionEffect::Many => HookDelivery::Wake,
			}
			.xok()
		})
	}

	/// One on each board, an old one that Trello stopped being started again.
	/// Trello asks `url` for its head first, so it must be served by now.
	fn register(
		&self,
		url: Url,
		_minted: StoredSecret,
	) -> Reply<Option<Timestamp>> {
		let (client, boards) = (self.client.clone(), self.boards.clone());
		let token = self.token.clone();
		Box::pin(async move {
			let url = url.to_string();
			let held =
				Self::webhooks_at(&client, &boards, &token, &url).await?;
			for board in &boards {
				let held = held.iter().find(|held| held.id_model == *board);
				let (action, request, resend) = match held {
					Some(held) if held.active => continue,
					Some(held) => (
						"start webhook",
						Request::put(TrelloClient::path(&[
							"webhooks", &held.id,
						])?)
						.with_json_body(&json!({ "active": true }))?,
						Resend::Safe,
					),
					None => (
						"add webhook",
						Request::post("webhooks").with_json_body(&json!({
							"description": "beet",
							"callbackURL": url,
							"idModel": board,
						}))?,
						Resend::Once {
							look: "register it again, which adds no second",
						},
					),
				};
				client.api.send(action, request, resend).await?;
			}
			None.xok()
		})
	}

	fn unregister(&self, url: Url) -> Reply {
		let (client, boards) = (self.client.clone(), self.boards.clone());
		let token = self.token.clone();
		Box::pin(async move {
			let url = url.to_string();
			for webhook in
				Self::webhooks_at(&client, &boards, &token, &url).await?
			{
				let request = Request::delete(TrelloClient::path(&[
					"webhooks",
					&webhook.id,
				])?);
				let answer = client
					.api
					.send("remove webhook", request, Resend::Safe)
					.await;
				// one gone already is as asked
				TrelloClient::found(answer)?;
			}
			OK
		})
	}
}
