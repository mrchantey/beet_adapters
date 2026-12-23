//! [`StripeMoney`], an amount as Stripe writes one.
use beet::prelude::*;

/// Between [`Money`] and the whole number Stripe writes one as, which is in the
/// currency's minor unit but for
/// [a few](https://docs.stripe.com/currencies#minor-units).
pub(crate) struct StripeMoney;

impl StripeMoney {
	/// How many digits after the point Stripe counts, `None` for a currency its
	/// table does not list.
	fn digits(currency: Currency) -> Option<u8> {
		match currency.as_str() {
			// taken as whole ariary, though it has a fifth beneath it
			"MGA" => 0,
			// no digits since, and still written with two
			"ISK" | "UGX" => 2,
			_ => match currency.decimal_digits() {
				digits @ (0 | 2) => digits,
				_ => return None,
			},
		}
		.xsome()
	}

	/// Powers of ten between Stripe's unit and the minor unit, up or down.
	fn shift(currency: Currency) -> Result<i32> {
		match Self::digits(currency) {
			Some(digits) => {
				(i32::from(currency.decimal_digits()) - i32::from(digits)).xok()
			}
			None => bevybail!(
				"Stripe does not say how it writes an amount of {currency}"
			),
		}
	}

	/// The amount `value` is of `currency`, in either case.
	///
	/// # Errors
	/// Errors where Stripe does not document how the currency is written, or
	/// the amount has a part the currency has no coin for.
	pub fn read(value: i64, currency: &str) -> Result<Money> {
		let currency = Currency::parse(currency)?;
		let shift = Self::shift(currency)?;
		let unit = 10_i64.pow(shift.unsigned_abs());
		let minor = match shift {
			0.. => value.checked_mul(unit),
			_ => (value % unit == 0).then(|| value / unit),
		};
		match minor {
			Some(minor) => Money::from_minor_units(minor, currency).xok(),
			None => bevybail!("{value} is no whole amount of {currency}"),
		}
	}

	/// `money` as the number and the code Stripe is sent.
	///
	/// # Errors
	/// As [`read`](Self::read) does.
	pub fn write(money: Money) -> Result<(String, String)> {
		let currency = money.currency();
		let shift = Self::shift(currency)?;
		let unit = 10_i64.pow(shift.unsigned_abs());
		let minor = money.minor_units();
		let value = match shift {
			0.. => (minor % unit == 0).then(|| minor / unit),
			_ => minor.checked_mul(unit),
		};
		match value {
			Some(value) => {
				(value.to_string(), currency.as_str().to_lowercase()).xok()
			}
			None => bevybail!("Stripe takes whole amounts of {currency} alone"),
		}
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// By the examples of <https://docs.stripe.com/currencies>.
	#[beet::test]
	fn writes_each_currency_as_stripe_does() {
		for (money, value) in [
			("10.99 USD", 1_099),
			("500 JPY", 500),
			("5 ISK", 500),
			("5 UGX", 500),
			("5 MGA", 5),
		] {
			let money = Money::parse(money).unwrap();
			let currency = money.currency().as_str().to_lowercase();
			StripeMoney::write(money)
				.unwrap()
				.xpect_eq((value.to_string(), currency.clone()));
			StripeMoney::read(value, &currency).unwrap().xpect_eq(money);
		}
	}

	#[beet::test]
	fn refuses_what_it_cannot_say() {
		StripeMoney::write(Money::parse("5.20 MGA").unwrap()).xpect_err();
		StripeMoney::read(550, "isk").xpect_err();
		StripeMoney::read(1_000, "kwd")
			.unwrap_err()
			.to_string()
			.xpect_contains("KWD");
	}
}
