//! [`AirtableChanges`], what has changed among the rows of a base.
use crate::base::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// The [payloads](https://airtable.com/developers/web/api/webhooks-overview) of
/// a webhook with no address, which Airtable writes down for a week to be read
/// by number.
///
/// The cursor is the webhook's id and the number to read from. Reading keeps
/// the webhook, which else lapses in a week.
#[derive(Clone)]
pub(crate) struct AirtableChanges {
	pub base: AirtableBase,
}

impl AirtableChanges {
	/// The word `watch` has for them.
	pub const RESOURCE: &'static str = "table-rows";
	const BETWEEN: char = ':';
	/// The most payloads a page holds.
	const PAGE: &'static str = "50";
	/// How long a payload is kept.
	const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

	/// Every change to a row, whoever made it.
	pub fn specification() -> Json {
		json!({ "options": { "filters": { "dataTypes": ["tableData"] } } })
	}

	/// Whether a webhook tells of every change to a row, however Airtable
	/// tells its specification back.
	fn is_whole(specification: &Json) -> bool {
		let filters = &specification["options"]["filters"];
		filters["dataTypes"] == json!(["tableData"])
			&& filters.as_object().is_some_and(|filters| {
				filters
					.iter()
					.all(|(name, by)| name == "dataTypes" || by.is_null())
			})
	}

	/// The webhooks of the base.
	pub async fn webhooks(base: &AirtableBase) -> Result<Vec<WireWebhook>> {
		base.api
			.send(
				"list webhooks",
				Request::get(Self::path(base, "").await?),
				Resend::Safe,
			)
			.await?
			.json::<WireWebhooks>()?
			.webhooks
			.into_iter()
			.filter(|webhook| WireId::is_of(WireId::WEBHOOK, &webhook.id))
			.collect::<Vec<_>>()
			.xok()
	}

	pub async fn path(base: &AirtableBase, rest: &str) -> Result<String> {
		format!("bases/{}/webhooks{rest}", base.base_id().await?).xok()
	}

	/// Remove a webhook, one gone already being as asked.
	pub async fn remove(base: &AirtableBase, webhook: &str) -> Result {
		let path = Self::path(base, &format!("/{webhook}")).await?;
		let answer = base
			.api
			.send("remove webhook", Request::delete(path), Resend::Safe)
			.await;
		match answer {
			Err(err)
				if AirtableBase::refusal(&err)
					!= Some(ApiFailureKind::NotFound) =>
			{
				Err(err)
			}
			_ => OK,
		}
	}

	fn cursor(webhook: &str, number: u64) -> ChangeCursor {
		ChangeCursor::new(format!("{webhook}{}{number}", Self::BETWEEN))
	}

	/// One change for each row `payloads` tell of, by its last, or `None` where
	/// what they tell of names no row.
	fn changes(payloads: Vec<Json>) -> Option<Vec<Change>> {
		let mut effects = Vec::<(SmolStr, u64, bool)>::new();
		let mut changes = Vec::new();
		for payload in payloads {
			let text = payload.to_string();
			let Ok(payload) = serde_json::from_value::<WirePayload>(payload)
			else {
				changes.push(Change::unread(
					Self::RESOURCE,
					format!("{:x}", digest_ext::stable_u64(text.as_bytes())),
					"a payload of a shape Airtable does not document",
				));
				continue;
			};
			// 1. what was never written down, or went with its table
			if payload.error || !payload.destroyed_table_ids.is_empty() {
				return None;
			}
			// 2. each row after what came before
			let mut effect = |table: &str, row: &SmolStr, is_removed: bool| {
				let item = SmolStr::from(format!("{table}:{row}"));
				effects.retain(|(held, ..)| *held != item);
				effects.push((
					item,
					payload.base_transaction_number,
					is_removed,
				));
			};
			for (table, change) in &payload.changed_tables_by_id {
				let rows = change
					.created_records_by_id
					.keys()
					.chain(change.changed_records_by_id.keys());
				for row in rows {
					effect(table, row, false);
				}
				for row in &change.destroyed_record_ids {
					effect(table, row, true);
				}
			}
			for (table, made) in &payload.created_tables_by_id {
				for row in made.records_by_id.keys() {
					effect(table, row, false);
				}
			}
		}
		changes.extend(effects.into_iter().map(
			|(item, number, is_removed)| match is_removed {
				false => Change::changed(Self::RESOURCE, item, number),
				true => Change {
					id: format!("{item}@{number}-removed").into(),
					resource: Self::RESOURCE.into(),
					event: ChangeEvent::Removed { item },
					body: None,
				},
			},
		));
		changes.xsome()
	}
}

impl ProductProvider for AirtableChanges {
	fn id(&self) -> &'static str { self.base.id() }
	fn describe(&self) -> String { self.base.describe() }
}

impl ChangeFeedProvider for AirtableChanges {
	fn lacks(&self, ability: ChangeAbility) -> Option<&'static str> {
		match ability {
			ChangeAbility::Removals
			| ChangeAbility::Lists
			| ChangeAbility::PollsBesideHook => None,
			ChangeAbility::Acknowledges => Some("payloads are read, not taken"),
			ChangeAbility::Waits => Some("no request waits for a payload"),
		}
	}
	fn resource(&self) -> SmolStr { Self::RESOURCE.into() }
	fn scope(&self) -> Reply<SmolStr> {
		let base = self.base.clone();
		Box::pin(async move { base.base_id().await })
	}
	/// A workspace that pays nothing has a thousand calls a month, of which
	/// this spends some seven hundred.
	fn interval(&self) -> Duration { Duration::from_secs(60 * 60) }
	fn retention(&self) -> Option<Duration> { Some(Self::KEPT) }

	/// From the next payload of the webhook there is, or of one made for this:
	/// a base has room for ten.
	fn start(&self) -> Reply<ChangeCursor> {
		let this = self.clone();
		Box::pin(async move {
			let held =
				Self::webhooks(&this.base)
					.await?
					.into_iter()
					.find(|webhook| {
						webhook.notification_url.is_none()
							&& webhook.is_hook_enabled
							&& Self::is_whole(&webhook.specification)
					});
			if let Some(held) = held {
				return Self::cursor(&held.id, held.cursor_for_next_payload)
					.xok();
			}
			let path = Self::path(&this.base, "").await?;
			let request = Request::post(path).with_json_body(
				&json!({ "specification": Self::specification() }),
			)?;
			let made = this
				.base
				.api
				.send("add webhook", request, Resend::Once {
					look: "ask again, one that was made being used",
				})
				.await?
				.json::<WireNewWebhook>()?;
			Self::cursor(&made.id, 1).xok()
		})
	}

	fn poll(&self, cursor: ChangeCursor) -> Reply<ChangePoll> {
		let this = self.clone();
		Box::pin(async move {
			// 1. where it got to
			let Some((webhook, number)) = cursor
				.as_str()
				.split_once(Self::BETWEEN)
				.filter(|(webhook, _)| WireId::is_of(WireId::WEBHOOK, webhook))
			else {
				return ChangePoll::Expired.xok();
			};
			// 2. what came after, a webhook removed or long lapsed being gone
			let path =
				Self::path(&this.base, &format!("/{webhook}/payloads")).await?;
			let request = Request::get(path)
				.with_param("cursor", number)
				.with_param("limit", Self::PAGE);
			let answer = this
				.base
				.api
				.send("list payloads", request, Resend::Safe)
				.await;
			let page = match answer {
				Ok(answer) => answer.json::<WirePayloads>()?,
				Err(err)
					if AirtableBase::refusal(&err)
						== Some(ApiFailureKind::NotFound) =>
				{
					return ChangePoll::Expired.xok();
				}
				Err(err) => return Err(err),
			};
			let more = page.might_have_more && !page.payloads.is_empty();
			// 3. one that stopped writing down, which another takes over from
			let is_broken =
				page.payloads.iter().any(|payload| payload["error"] == true);
			if is_broken {
				Self::remove(&this.base, webhook).await?;
			}
			let Some(changes) = Self::changes(page.payloads) else {
				return ChangePoll::Expired.xok();
			};
			ChangePoll::Changes {
				changes,
				cursor: Self::cursor(webhook, page.cursor),
				more,
			}
			.xok()
		})
	}

	/// Every row of each table in turn, by the table and where in it.
	fn list(&self, page: Option<PageCursor>) -> Reply<Paged<SmolStr>> {
		const ACTION: &str = "list every row";
		let this = self.clone();
		Box::pin(async move {
			let tables = this.base.all_tables(ACTION).await?;
			let (named, offset) = match &page {
				Some(page) => match page.as_str().split_once(Self::BETWEEN) {
					Some((table, offset)) => (Some(table), Some(offset)),
					None => (Some(page.as_str()), None),
				},
				None => (None, None),
			};
			// one removed meanwhile begins the list again
			let index = match named {
				Some(named) => {
					tables.iter().position(|table| table.id == named)
				}
				None => Some(0),
			}
			.ok_or_else(|| {
				AirtableBase::failure(
					ACTION,
					ApiFailureKind::CursorExpired,
					"a table was removed as it was listed",
				)
			})?;
			let Some(table) = tables.get(index) else {
				return Paged {
					items: Vec::new(),
					next: None,
				}
				.xok();
			};
			let records = this
				.base
				.records(ACTION, &table.id, RowQuery {
					page: offset,
					field: Some(&table.primary),
					..default()
				})
				.await?;
			let next = match records.offset {
				Some(offset) => {
					Some(format!("{}{}{offset}", table.id, Self::BETWEEN))
				}
				None => tables.get(index + 1).map(|next| next.id.to_string()),
			};
			Paged {
				items: records
					.records
					.iter()
					.map(|record| {
						SmolStr::from(format!("{}:{}", table.id, record.id))
					})
					.collect(),
				next: next.map(PageCursor::new),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn payload(number: u64, table: Json) -> Json {
		json!({
			"timestamp": "2027-03-01T09:30:00.000Z",
			"baseTransactionNumber": number,
			"payloadFormat": "v0",
			"changedTablesById": { "tbl1": table },
		})
	}

	/// The last thing done to a row is what is told of it.
	#[beet::test]
	fn tells_of_a_row_once() {
		let cells = json!({ "cellValuesByFieldId": {} });
		let changes = AirtableChanges::changes(vec![
			payload(
				4,
				json!({ "createdRecordsById": {
				"recA": cells, "recB": cells
			} }),
			),
			payload(
				5,
				json!({ "changedRecordsById": {
				"recA": { "current": cells }
			} }),
			),
			payload(6, json!({ "destroyedRecordIds": ["recB"] })),
			payload(7, json!({ "changedFieldsById": {} })),
			json!({ "changedTablesById": [] }),
		])
		.unwrap();
		changes
			.iter()
			.map(|change| (change.id.as_str(), change.event.name()))
			.skip(1)
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				("tbl1:recA@5", "changed"),
				("tbl1:recB@6-removed", "removed"),
			]);
		changes[0].event.name().xpect_eq("unread");
	}

	/// What names no row is caught up with by listing them.
	#[beet::test]
	fn follows_no_table_removed() {
		for payload in [
			json!({ "destroyedTableIds": ["tbl1"] }),
			json!({ "error": true, "code": "INVALID_HOOK" }),
		] {
			AirtableChanges::changes(vec![payload]).xpect_none();
		}
	}
}
