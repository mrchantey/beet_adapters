//! Prices that hold their tax, which QuickBooks keeps without it.
//!
//! A line is sent net, by the
//! [guide to sales tax](https://developer.intuit.com/app/developer/qbo/docs/workflows/calculate-sales-tax/automated-sales-tax-for-non-us-locales)
//! outside the United States, with the tax of each rate beside, so its rates
//! are read first and the total is what the prices came to.
use crate::product::QuickBooksCompany;
use crate::query::Query;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// One rate of a tax code.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CodeRate {
	pub id: SmolStr,
	/// Out of a hundred.
	pub percent: Decimal,
}

/// The rates of each tax code an invoice names.
#[derive(Debug, Default)]
pub(crate) struct CodeRates(HashMap<TaxCodeId, Vec<CodeRate>>);

/// A line taken apart into what it is before tax and the tax of each rate.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NetLine {
	pub net: Money,
	/// The rate's id and what it adds.
	pub taxes: Vec<(SmolStr, Money)>,
}

impl QuickBooksCompany {
	/// The rates of the codes `invoice` names, those of a sale or a purchase as
	/// it is.
	pub(crate) async fn code_rates(
		&self,
		invoice: &NewInvoice,
	) -> Result<CodeRates> {
		let ids = invoice
			.lines
			.iter()
			.filter_map(|line| line.tax_code.clone())
			.collect::<HashSet<_>>();
		// 1. the rates each code is made of
		let mut codes = Vec::new();
		for id in ids {
			#[derive(Deserialize)]
			struct Reply {
				#[serde(rename = "TaxCode")]
				code: WireTaxCode,
			}
			let code = self
				.find::<Reply>("get tax code", format!("taxcode/{id}"))
				.await?
				.ok_or_else(|| {
					bevyhow!("there is no tax code `{id}`, so nothing was sent")
				})?
				.code;
			let rates = match invoice.direction {
				InvoiceDirection::Receivable => code.sales_tax_rate_list,
				InvoiceDirection::Payable => code.purchase_tax_rate_list,
			}
			.tax_rate_detail;
			if rates.iter().any(|rate| {
				rate.tax_type_applicable
					.as_ref()
					.is_some_and(|kind| kind != "TaxOnAmount")
			}) {
				bevybail!(
					"the tax code `{}` taxes a tax, which cannot be taken out \
					 of a price: enter the invoice without its tax",
					code.name
				);
			}
			codes.push((id, rates));
		}
		// 2. what each rate is
		let percents = self
			.query_all::<WireTaxRate>("list tax rates", &Query::new("TaxRate"))
			.await?
			.into_iter()
			.map(|rate| (rate.id, rate.rate_value.0))
			.collect::<HashMap<_, _>>();
		codes
			.into_iter()
			.map(|(id, rates)| {
				let rates = rates
					.into_iter()
					.map(|rate| {
						let id = rate.tax_rate_ref.value;
						let percent =
							percents.get(&id).copied().ok_or_else(|| {
								bevyhow!("there is no tax rate `{id}`")
							})?;
						CodeRate { id, percent }.xok()
					})
					.collect::<Result<Vec<_>>>()?;
				(id, rates).xok()
			})
			.collect::<Result<HashMap<_, _>>>()?
			.xmap(CodeRates)
			.xok()
	}
}

impl CodeRates {
	/// What `line` is before tax, `gross` being what its prices come to.
	pub fn split(
		&self,
		line: &NewInvoiceLine,
		gross: Money,
	) -> Result<NetLine> {
		let rates = line
			.tax_code
			.as_ref()
			.and_then(|code| self.0.get(code))
			.map(Vec::as_slice)
			.unwrap_or_default();
		NetLine::split(gross, rates)
	}

	/// The tax of `lines` as an invoice says it, a line for each rate.
	pub fn write(lines: &[NetLine]) -> Result<Json> {
		let mut rates = Vec::<(SmolStr, Money, Money)>::new();
		for line in lines {
			for (id, tax) in &line.taxes {
				match rates.iter_mut().find(|(held, ..)| held == id) {
					Some((_, taxed, total)) => {
						*taxed = taxed.checked_add(line.net)?;
						*total = total.checked_add(*tax)?;
					}
					None => rates.push((id.clone(), line.net, *tax)),
				}
			}
		}
		let total = rates
			.iter()
			.fold(0, |sum, (.., tax)| sum + Decimal::from(*tax).millionths());
		json!({
			"TotalTax": Decimal::from_millionths(total),
			"TaxLine": rates
				.iter()
				.map(|(id, taxed, tax)| json!({
					"Amount": Decimal::from(*tax),
					"DetailType": "TaxLineDetail",
					"TaxLineDetail": {
						"TaxRateRef": { "value": id },
						"PercentBased": true,
						"NetAmountTaxable": Decimal::from(*taxed),
					},
				}))
				.collect::<Vec<_>>(),
		})
		.xok()
	}
}

impl NetLine {
	/// `gross` before `rates`, to the currency's own place, whose taxes come to
	/// exactly the rest.
	fn split(gross: Money, rates: &[CodeRate]) -> Result<Self> {
		// a hundred percent, in millionths of one
		const WHOLE: i128 = 100_000_000;
		let round = |amount: i128, by: i128| {
			let half = by / 2 * amount.signum();
			(amount + half) / by
		};
		let money = |units: i128| {
			i64::try_from(units)
				.map(|units| Money::from_minor_units(units, gross.currency()))
				.map_err(|_| bevyhow!("{gross} is out of range"))
		};
		let total = rates
			.iter()
			.map(|rate| rate.percent.millionths())
			.sum::<i128>();
		if WHOLE + total <= 0 {
			bevybail!("a tax takes more than the price");
		}
		let units = gross.minor_units() as i128;
		let net = round(units * WHOLE, WHOLE + total);
		// each rate its share, what rounding leaves over going to the last
		let mut left = units - net;
		let last = rates.iter().rposition(|rate| rate.percent != default());
		let taxes = rates
			.iter()
			.enumerate()
			.map(|(index, rate)| {
				let tax = match Some(index) == last {
					true => left,
					false => round(net * rate.percent.millionths(), WHOLE),
				};
				left -= tax;
				(rate.id.clone(), money(tax)?).xok()
			})
			.collect::<Result<Vec<_>>>()?;
		Self {
			net: money(net)?,
			taxes,
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn money(text: &str) -> Money {
		Money::parse_decimal(text, Currency::parse("GBP").unwrap()).unwrap()
	}

	fn rate(id: &str, percent: &str) -> CodeRate {
		CodeRate {
			id: id.into(),
			percent: Decimal::parse(percent).unwrap(),
		}
	}

	/// The guide's own invoices: £20.00, and five lines of £4.00, both at 20%.
	#[beet::test]
	fn takes_a_tax_out() {
		let rates = [rate("4", "20")];
		let line = NetLine::split(money("20"), &rates).unwrap();
		line.net.xpect_eq(money("16.67"));
		CodeRates::write(&[line]).unwrap()["TotalTax"].xpect_eq(json!(3.33));

		let lines = (0..5)
			.map(|_| NetLine::split(money("4"), &rates).unwrap())
			.collect::<Vec<_>>();
		lines[0].net.xpect_eq(money("3.33"));
		let detail = CodeRates::write(&lines).unwrap();
		detail["TotalTax"].xpect_eq(json!(3.35));
		detail["TaxLine"][0]["TaxLineDetail"]["NetAmountTaxable"]
			.xpect_eq(json!(16.65));
	}

	#[beet::test]
	fn shares_a_tax_among_rates() {
		let line = NetLine::split(money("10"), &[
			rate("1", "5"),
			rate("2", "9.975"),
			rate("3", "0"),
		])
		.unwrap();
		line.net.xpect_eq(money("8.70"));
		line.taxes.xpect_eq(vec![
			("1".into(), money("0.44")),
			("2".into(), money("0.86")),
			("3".into(), money("0")),
		]);
		// none at all
		NetLine::split(money("10"), &[]).unwrap().xpect_eq(NetLine {
			net: money("10"),
			taxes: default(),
		});
	}
}
