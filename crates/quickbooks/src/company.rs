//! What a company says of itself: where it is, its own currency and up to when
//! its books are closed.
use crate::product::QuickBooksCompany;
use crate::query::Query;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// What about a company never changes, and changes how it is written to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CompanyLocale {
	/// Whose tax is worked out from an address, so a line says only whether it
	/// is taxed and no price holds any.
	pub is_united_states: bool,
	/// The currency its books are in.
	pub home: Currency,
}

/// A [`CompanyLocale`], asked for once.
#[derive(Debug, Default, Clone)]
pub(crate) struct CompanyLocaleRef(Arc<Mutex<Option<CompanyLocale>>>);

impl CompanyLocaleRef {
	/// The answer, once something has asked for it.
	pub fn known(&self) -> Option<CompanyLocale> {
		*self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

impl QuickBooksCompany {
	/// Where the company is, asking it the first time.
	pub(crate) async fn locale(&self) -> Result<CompanyLocale> {
		if let Some(locale) = self.locale.known() {
			return locale.xok();
		}
		let company = self
			.query_all::<WireCompany>("get company", &Query::new("CompanyInfo"))
			.await?
			.into_iter()
			.next()
			.ok_or_else(|| bevyhow!("the company says nothing of itself"))?;
		let home = self.preferences().await?.currency_prefs.home_currency;
		let locale = CompanyLocale {
			is_united_states: matches!(
				company.country.as_deref(),
				Some("US" | "USA")
			),
			home: Currency::parse(&home.value)?,
		};
		*self.locale.0.lock().unwrap_or_else(PoisonError::into_inner) =
			Some(locale);
		locale.xok()
	}

	async fn preferences(&self) -> Result<WirePreferences> {
		self.find::<WirePreferencesReply>(
			"get preferences",
			"preferences".into(),
		)
		.await?
		.ok_or_else(|| bevyhow!("the company has no preferences"))?
		.preferences
		.xok()
	}

	/// A refusal as [`AccountingError::PeriodLocked`] where the books are
	/// closed on `day`, the refusal naming no day of its own.
	pub(crate) async fn explain_closed<T>(
		&self,
		answer: Result<T>,
		day: Date,
	) -> Result<T> {
		match answer {
			Err(err) if Self::is_code(&err, &["6200", "6210"]) => {
				let until = self
					.preferences()
					.await
					.ok()
					.and_then(|held| held.accounting_info_prefs.book_close_date)
					.map_or(day, |until| until.max(day));
				Err(AccountingError::PeriodLocked { until }.into())
			}
			answer => answer,
		}
	}
}
