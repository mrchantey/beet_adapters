//! What PayPal says beside its contract: the account's own history.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// A page of an account's history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PayPalHistory {
	pub items: Vec<PayPalRow>,
	pub next: Option<PageCursor>,
	/// What came after this is not in it yet, whatever range was asked for.
	pub complete_until: Option<Timestamp>,
}

/// One movement of money, in or out, however it was made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PayPalRow {
	pub id: SmolStr,
	/// What it is of, ie the payment a refund gives back.
	pub reference: Option<SmolStr>,
	/// What kind it is, by PayPal's
	/// [codes](https://developer.paypal.com/reports/reference/t-codes/), ie
	/// `T0006`, or `T1107` for a refund.
	pub code: SmolStr,
	/// `S` done, `P` pending, `D` denied and `V` reversed.
	pub status: SmolStr,
	pub created: Timestamp,
	/// Negative for what went out.
	pub amount: Money,
	pub fee: Option<Money>,
	pub invoice: Option<SmolStr>,
	pub name: Option<SmolStr>,
	pub email: Option<SmolStr>,
}

#[derive(Deserialize)]
struct WireHistory {
	#[serde(default)]
	transaction_details: Vec<WireRow>,
	last_refreshed_datetime: Option<WireTime>,
	page: Option<u32>,
	total_pages: Option<u32>,
}

#[derive(Deserialize)]
struct WireRow {
	transaction_info: WireRowInfo,
	#[serde(default)]
	payer_info: WireRowPayer,
}

#[derive(Deserialize)]
struct WireRowInfo {
	transaction_id: SmolStr,
	paypal_reference_id: Option<SmolStr>,
	#[serde(default)]
	transaction_event_code: SmolStr,
	#[serde(default)]
	transaction_status: SmolStr,
	transaction_initiation_date: WireTime,
	transaction_amount: WireMoney,
	fee_amount: Option<WireMoney>,
	invoice_id: Option<SmolStr>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireRowPayer {
	email_address: Option<SmolStr>,
	payer_name: WireRowName,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WireRowName {
	given_name: Option<SmolStr>,
	surname: Option<SmolStr>,
	alternate_full_name: Option<SmolStr>,
}

impl WireRow {
	fn read(self) -> Result<PayPalRow> {
		let Self {
			transaction_info: info,
			payer_info: payer,
		} = self;
		let name = payer.payer_name;
		PayPalRow {
			id: info.transaction_id,
			reference: info.paypal_reference_id,
			code: info.transaction_event_code,
			status: info.transaction_status,
			created: info.transaction_initiation_date.0,
			amount: info.transaction_amount.read()?,
			fee: info.fee_amount.map(|fee| fee.read()).transpose()?,
			invoice: info.invoice_id,
			name: name.alternate_full_name.or_else(|| {
				let whole = [name.given_name, name.surname]
					.into_iter()
					.flatten()
					.collect::<Vec<_>>()
					.join(" ");
				(!whole.is_empty()).then(|| whole.into())
			}),
			email: payer.email_address,
		}
		.xok()
	}
}

/// What came in and went out of the account, however it was made, a page at a
/// time. It is some three hours behind, `complete_until` saying how far it
/// reaches.
#[action(exchange)]
#[derive(Debug, Default, Clone, Component, Reflect)]
#[reflect(Component, Default)]
pub async fn PayPalTransactions(
	/// Begun at or after this, within three years, ie `2026-07-01`.
	#[param]
	since: PrecisionDate,
	/// Begun before this, at most 31 days later (default now).
	#[param]
	until: Option<PrecisionDate>,
	/// Where the last page said to go on.
	#[param]
	page: Option<SmolStr>,
	cx: ActionContext<RequestParts>,
) -> Result<MediaBytes> {
	let since = since.timestamp()?;
	let until = match until {
		Some(until) => until.timestamp()?,
		None => Timestamp::now(),
	};
	let history = ProductMount::own_of::<PayPalClient>(&cx.caller)
		.await?
		.history(since, until, page)
		.await?;
	MediaBytes::serialize(MediaType::Json, &history)
}

impl PayPalClient {
	/// [Search the history](https://developer.paypal.com/api/transaction-search/v1/).
	async fn history(
		&self,
		since: Timestamp,
		until: Timestamp,
		page: Option<SmolStr>,
	) -> Result<PayPalHistory> {
		const MOST: Duration = Duration::from_secs(31 * 24 * 60 * 60);
		if until <= since {
			bevybail!("a range ends after it begins: `--until` is excluded");
		}
		if since + MOST < until {
			bevybail!("PayPal shows 31 days of its history at a time");
		}
		// the end is within its range, and this one's is not
		let last = Timestamp::from_millis(until.millis() - 1);
		let request = Request::get("v1/reporting/transactions")
			.with_param("start_date", &since.format_iso8601())
			.with_param("end_date", &last.format_iso8601())
			.with_param("fields", "transaction_info,payer_info")
			.with_param("page_size", "100")
			.with_param("page", page.as_deref().unwrap_or("1"));
		let found = self
			.read::<WireHistory>("list transactions", request)
			.await?;
		PayPalHistory {
			next: match (found.page, found.total_pages) {
				(Some(page), Some(pages)) if page < pages => {
					Some(PageCursor::new((page + 1).to_string()))
				}
				_ => None,
			},
			complete_until: found.last_refreshed_datetime.map(|time| time.0),
			items: found
				.transaction_details
				.into_iter()
				.map(WireRow::read)
				.collect::<Result<_>>()?,
		}
		.xok()
	}
}
