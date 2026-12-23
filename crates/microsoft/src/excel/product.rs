//! [`Excel`], the tag.
use super::tables::*;
use super::workbook::*;
use crate::graph::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The tables of one workbook a [`MicrosoftAccount`] of an organization may
/// open, on [`SharedTables`].
///
/// ```bsx
/// <Excel account=$entity:office workbook="Shop/Orders.xlsx"
/// 	verbs=["table", "table/append"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Excel>)]
pub struct Excel {
	#[entities]
	pub account: Entity,
	/// Its path from the top of its drive.
	pub workbook: SmolStr,
	/// The address of a SharePoint site, whose default library it is in then,
	/// ie `https://contoso.sharepoint.com/sites/garden`.
	#[reflect(default)]
	pub site: Option<SmolStr>,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
}

impl ProductTag for Excel {
	const ID: &'static str = "excel";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }

	/// The page of each method names one that writes, those that read among
	/// them, the least first.
	fn scopes() -> Vec<ScopeNeed> {
		[
			"table/list",
			"table/columns",
			"table/rows",
			"table/find",
			"table/append",
			"table/update",
			"table/upsert",
			"table/remove",
		]
		.into_iter()
		.map(|used_by| {
			MicrosoftAccount::need(used_by, &[
				&["Files.ReadWrite"],
				&["Files.ReadWrite.All"],
				&["Sites.ReadWrite.All"],
			])
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		mount.vendor::<MicrosoftAccount>()?;
		let book = Workbook::new(
			GraphApi::workbook(mount)?,
			self.site.as_deref(),
			&self.workbook,
		)?;
		mount.contract(SharedTables::new(ExcelTables { book }))
	}
}
