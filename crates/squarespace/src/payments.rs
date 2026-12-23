//! The payments of a [`SquarespaceClient`], each one of a
//! [document](https://developers.squarespace.com/commerce-apis/transactions-overview)
//! of an order or a donation, so named by both, ie `<document>:<payment>`.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireDocument {
	id: SmolStr,
	created_on: WireTime,
	pub modified_on: WireTime,
	/// `None` for a donation.
	sales_order_id: Option<SmolStr>,
	customer_email: Option<SmolStr>,
	/// Only what was taken already.
	payments: Option<Vec<WirePayment>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePayment {
	id: SmolStr,
	amount: WireMoney,
	refunded_amount: Option<WireMoney>,
	paid_on: Option<WireTime>,
}

impl WireDocument {
	/// What each of its payments is called.
	pub fn ids(&self) -> Vec<SmolStr> {
		self.payments
			.iter()
			.flatten()
			.map(|payment| format!("{}:{}", self.id, payment.id).into())
			.collect()
	}

	/// As the site says it, whose word on whether it is a test is
	/// [`SquarespaceClient::mark_tests`]'s to add.
	fn read(self) -> Result<Vec<Payment>> {
		let ids = self.ids();
		let order = WireText::read(self.sales_order_id)
			.map(|id| OrderId::parse(&id))
			.transpose()?;
		let buyer = Buyer {
			contact: None,
			name: None,
			email: WireText::read(self.customer_email),
		};
		self.payments
			.unwrap_or_default()
			.into_iter()
			.zip(ids)
			.map(|(payment, id)| {
				let amount = payment.amount.read()?;
				Payment {
					id: PaymentId::parse(&id)?,
					created: payment.paid_on.unwrap_or(self.created_on).0,
					status: match payment.paid_on {
						Some(_) => PaymentStatus::Paid,
						None => PaymentStatus::Pending,
					},
					amount,
					refunded: WireMoney::read_or_none(
						payment.refunded_amount.as_ref(),
						amount.currency(),
					)?,
					buyer: buyer.clone(),
					order: order.clone(),
					is_test: false,
				}
				.xok()
			})
			.collect()
	}
}

impl SquarespaceClient {
	const TRANSACTIONS: &'static str = "1.0/commerce/transactions";

	pub(crate) fn transactions() -> Listing {
		Listing::new("list transactions", Self::TRANSACTIONS)
	}

	/// Say which of `payments` were made in test mode, which only the order of
	/// each tells. A donation has none, so is taken as given.
	async fn mark_tests(
		&self,
		mut payments: Vec<Payment>,
	) -> Result<Vec<Payment>> {
		let mut orders = payments
			.iter()
			.filter_map(|payment| payment.order.clone())
			.collect::<Vec<_>>();
		orders.sort();
		orders.dedup();
		let tests = async_ext::try_join_all_bounded(
			3,
			orders.into_iter().map(|order| {
				let this = self.clone();
				async move {
					OrderProvider::get(&this, order)
						.await?
						.filter(|order| order.is_test)
						.map(|order| order.id)
						.xok::<BevyError>()
				}
			}),
		)
		.await?
		.into_iter()
		.flatten()
		.collect::<HashSet<_>>();
		for payment in &mut payments {
			payment.is_test = payment
				.order
				.as_ref()
				.is_some_and(|order| tests.contains(order));
		}
		payments.xok()
	}
}

impl PaymentProvider for SquarespaceClient {
	fn lacks(&self, ability: PaymentAbility) -> Option<&'static str> {
		match ability {
			PaymentAbility::ListByTime | PaymentAbility::ListByOrder => None,
			PaymentAbility::Refund
			| PaymentAbility::ReadRefund
			| PaymentAbility::KeepsRefunds
			| PaymentAbility::Keyed => Some(
				"no call gives money back: a person does in the site's orders \
				 panel, and what they gave back is read",
			),
			PaymentAbility::CreateLink => Some(
				"no call makes a checkout, a link to pay being made in the \
				 site itself",
			),
		}
	}

	/// By time, the documents changed since then, a payment being a change of
	/// its own.
	fn list(
		&self,
		scope: PaymentScope,
		page: Option<PageCursor>,
	) -> Reply<Paged<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			let listing = match &scope {
				PaymentScope::Made(range) => {
					Self::transactions().changed_since(Some(range.since))
				}
				PaymentScope::Order(order) => {
					Self::transactions().with("orderId", order.as_str())
				}
			};
			let Paged { items, next } =
				this.page::<WireDocument>(&listing, page.as_ref()).await?;
			let payments = items
				.into_iter()
				.map(WireDocument::read)
				.collect::<Result<Vec<_>>>()?
				.into_iter()
				.flatten()
				.filter(|payment| match &scope {
					PaymentScope::Made(range) => {
						payment.created >= range.since
							&& payment.created < range.until
					}
					PaymentScope::Order(order) => {
						payment.order.as_ref() == Some(order)
					}
				})
				.collect();
			Paged {
				items: this.mark_tests(payments).await?,
				next,
			}
			.xok()
		})
	}

	fn get(&self, payment: PaymentId) -> Reply<Option<Payment>> {
		let this = self.clone();
		Box::pin(async move {
			let Some((document, _)) = payment.as_str().split_once(':') else {
				return None.xok();
			};
			let Some(document) = this
				.find_row::<WireDocument>(
					"get transaction",
					Self::TRANSACTIONS,
					document,
				)
				.await?
			else {
				return None.xok();
			};
			let payments = document
				.read()?
				.into_iter()
				.filter(|held| held.id == payment)
				.collect();
			this.mark_tests(payments).await?.pop().xok()
		})
	}
}
