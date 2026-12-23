//! [`GoogleSheets`], the tag.
use super::api::*;
use super::tables::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The tables of one spreadsheet of a [`GoogleAccount`], on [`SharedTables`].
///
/// ```bsx
/// <GoogleSheets account=$entity:office
/// 	spreadsheet="1OrdersOfThePottery"
/// 	verbs=["table", "table/append"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleSheets>)]
pub struct GoogleSheets {
	#[entities]
	pub account: Entity,
	/// Its id, the part of its address between `/d/` and `/edit`.
	pub spreadsheet: SmolStr,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl GoogleSheets {
	const ALL: &'static str = "https://www.googleapis.com/auth/spreadsheets";
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/spreadsheets.readonly";
	const DRIVE: &'static str = "https://www.googleapis.com/auth/drive";
	const DRIVE_READONLY: &'static str =
		"https://www.googleapis.com/auth/drive.readonly";
	/// Reaches no spreadsheet but those an app made or was handed.
	const DRIVE_FILE: &'static str =
		"https://www.googleapis.com/auth/drive.file";
}

impl ProductTag for GoogleSheets {
	const ID: &'static str = "google_sheets";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// As the discovery document lists them for each method.
	fn scopes() -> Vec<ScopeNeed> {
		let read: &[&str] = &[
			Self::READONLY,
			Self::ALL,
			Self::DRIVE_FILE,
			Self::DRIVE_READONLY,
			Self::DRIVE,
		];
		let write: &[&str] = &[Self::ALL, Self::DRIVE_FILE, Self::DRIVE];
		[
			("table/list", read),
			("table/columns", read),
			("table/rows", read),
			("table/find", read),
			("table/append", write),
			("table/update", write),
			("table/upsert", write),
			("table/remove", write),
		]
		.into_iter()
		.map(|(used_by, any_of)| ScopeNeed {
			used_by,
			any_of: any_of
				.iter()
				.map(|scope| [*scope].into_iter().collect())
				.collect(),
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<GoogleAccount>()?;
		let is_id = !self.spreadsheet.is_empty()
			&& self.spreadsheet.chars().all(|letter| {
				letter.is_ascii_alphanumeric() || "-_".contains(letter)
			});
		if !is_id {
			bevybail!(
				"`{}` is no spreadsheet's id, the part of its address between \
				 `/d/` and `/edit`",
				self.spreadsheet
			);
		}
		let api = mount.api(
			Url::parse("https://sheets.googleapis.com/")?,
			Audience::Account,
			GoogleReader,
		)?;
		// the 60 reads and 60 writes a minute that one person has
		let api = mount.paced(api, Pace {
			at_once: 4,
			per_minute: 60,
			..Pace::UNLIMITED
		})?;
		mount.contract(SharedTables::new(GoogleSheetsTables {
			api: SheetsApi {
				api,
				spreadsheet: self.spreadsheet.clone(),
			},
		}))
	}
}
