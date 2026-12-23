//! The suite of [`SharedTables`].
use super::*;
use crate::prelude::*;
use beet::prelude::*;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// What a mock holds for the suite of [`SharedTables`].
///
/// No text of `label` begins `check`, which the suite's own rows do.
#[derive(Clone)]
pub struct SharedTableMockIds {
	/// A table of at least three pages, holding a blank row among them where
	/// its vendor can. One only read is run through what reads, and is asked
	/// each write.
	pub table: SharedTableId,
	/// Its name.
	pub name: SmolStr,
	/// How many rows of it are not blank.
	pub rows: usize,
	/// A column of any text, every row's another.
	pub label: SmolStr,
	/// A column of numbers, no row's zero or less.
	pub number: SmolStr,
	/// A column the product works out, `None` where it has none.
	pub computed: Option<SmolStr>,
	/// A column of one choice, and each there is. `None` where the product
	/// types no column.
	pub choice: Option<(SmolStr, Vec<SmolStr>)>,
	/// A column of days, `None` where the product types no column.
	pub day: Option<SmolStr>,
	/// A table with two columns of one name, `None` where its vendor refuses
	/// one.
	pub twins: Option<SharedTableId>,
	/// Adds a row to `table` above every other, its `label` the text given, as
	/// a person does.
	pub insert_first: Arc<dyn Fn(&str) + Send + Sync>,
}

impl ContractSuite for SharedTables {
	type MockIds = SharedTableMockIds;

	fn run(handle: Self, mock: MockTransport, ids: Self::MockIds) -> Reply {
		Box::pin(async move {
			let suite = SharedTablesSuite {
				checks: ContractChecks::new(&mock),
				handle,
				ids,
			};
			suite.lists().await?;
			suite.columns().await?;
			suite.rows().await?;
			suite.finds().await?;
			if suite.is_only_read() {
				suite.refuses_writes().await?;
				return suite.checks.hides_credential(&suite.handle);
			}
			suite.appends().await?;
			suite.text_stays_text().await?;
			suite.refuses_columns().await?;
			suite.types().await?;
			suite.updates().await?;
			suite.upserts().await?;
			suite.removes().await?;
			suite.meets_a_person().await?;
			suite.settles().await?;
			suite.checks.hides_credential(&suite.handle)
		})
	}
}

struct SharedTablesSuite {
	checks: ContractChecks,
	handle: SharedTables,
	ids: SharedTableMockIds,
}

impl SharedTablesSuite {
	fn table(&self) -> SharedTableId { self.ids.table.clone() }

	fn is_only_read(&self) -> bool { self.handle.is_only_read(&self.ids.table) }

	/// Each write is refused of a table only read, before anything is sent.
	async fn refuses_writes(&self) -> Result {
		let row = self
			.all()
			.await?
			.pop()
			.ok_or_else(|| bevyhow!("give the mock a row"))?
			.reference;
		let table = || self.table();
		let cells = || self.cells("check only read", 1);
		let label = self.ids.label.clone();
		let before = self.checks.mock().calls().len();
		let token = CallToken::mint();
		for (what, answer) in [
			(
				"append",
				self.handle
					.append(table(), vec![cells()], token)
					.await
					.map(drop),
			),
			(
				"update",
				self.handle
					.update(table(), row.clone(), cells())
					.await
					.map(drop),
			),
			(
				"upsert",
				self.handle.upsert(table(), label, cells()).await.map(drop),
			),
			("remove", self.handle.remove(table(), row).await),
		] {
			let is_refused = answer.is_err_and(|err| {
				matches!(
					err.downcast_ref::<SharedTablesError>(),
					Some(SharedTablesError::ReadOnly { .. })
				)
			});
			self.expect(what, "`ReadOnly` of a table only read", is_refused)?;
		}
		let after = self.checks.mock().calls().len();
		self.expect("append", "refusal before anything is sent", {
			before == after
		})
	}

	/// The cells of a row of the suite's own.
	fn cells(&self, label: &str, number: i64) -> Map {
		Map::new([
			(self.ids.label.clone(), Value::Str(label.into())),
			(self.ids.number.clone(), Value::Int(number)),
		])
	}

	async fn lists(&self) -> Result {
		self.checks.read("list", || self.handle.tables()).await?;
		let named = self.handle.table(&self.ids.name).await;
		let named = self.checks.ok("list", named)?;
		self.expect("list", "table by its name", named.id == self.ids.table)
	}

	async fn columns(&self) -> Result {
		let ask = || self.handle.columns(self.table());
		self.checks.read("columns", ask).await?;
		self.checks.missing_parent("columns", ask).await?;
		let columns = self.checks.ok("columns", ask().await)?;
		// 1. what each holds
		let find = |name: &SmolStr| {
			columns
				.iter()
				.find(|column| column.schema.key == *name)
				.ok_or_else(|| bevyhow!("`columns` left out `{name}`"))
		};
		let label = find(&self.ids.label)?;
		let number = find(&self.ids.number)?;
		self.expect(
			"columns",
			"writable columns as such",
			[label, number]
				.iter()
				.all(|column| column.writable != self.is_only_read()),
		)?;
		let is_typed = self.handle.supports(SharedTableAbility::TypedColumns);
		let holds_text =
			|schema: &ValueSchema| matches!(schema, ValueSchema::String(_));
		let holds_number =
			|schema: &ValueSchema| matches!(schema, ValueSchema::F64(_));
		self.expect("columns", "schemas", match is_typed {
			true => {
				holds_text(&label.schema.schema)
					&& holds_number(&number.schema.schema)
			}
			false => {
				label.schema.schema == ValueSchema::Any
					|| holds_text(&label.schema.schema)
			}
		})?;
		if let Some(computed) = &self.ids.computed {
			let computed = find(computed)?;
			self.expect(
				"columns",
				"computed column as not writable",
				!computed.writable,
			)?;
		}
		if let Some((choice, choices)) = &self.ids.choice {
			let ValueSchema::Enum(schema) = &find(choice)?.schema.schema else {
				bevybail!("`columns` gave no `EnumSchema` for `{choice}`");
			};
			let is_whole = schema
				.variants
				.iter()
				.map(|variant| &variant.name)
				.eq(choices);
			self.expect("columns", "choices", is_whole)?;
		}
		if let Some(day) = &self.ids.day {
			let day = find(day)?;
			self.expect(
				"columns",
				"day as text, its description saying so",
				holds_text(&day.schema.schema)
					&& day.schema.description.is_some(),
			)?;
		}
		// 2. two of one name
		if let Some(twins) = &self.ids.twins {
			let answer = self.handle.columns(twins.clone()).await;
			self.expect("columns", "refusal of twins", answer.is_err())?;
		}
		OK
	}

	/// Every row once, each with every column and no other.
	async fn rows(&self) -> Result {
		let ask = |page| self.handle.rows(self.table(), page);
		let rows = self.checks.pages("rows", ask).await?;
		if rows.len() != self.ids.rows {
			bevybail!(
				"`rows` gave {} rows, where its mock holds {} that are not \
				 blank",
				rows.len(),
				self.ids.rows
			);
		}
		let references = rows
			.iter()
			.map(|row| row.reference.clone())
			.collect::<HashSet<_>>();
		self.expect(
			"rows",
			"references, each its own",
			references.len() == rows.len(),
		)?;
		let columns = self.handle.columns(self.table()).await;
		let columns = self.checks.ok("columns", columns)?;
		let is_whole = rows.iter().all(|row| {
			row.cells.len() == columns.len()
				&& columns
					.iter()
					.all(|column| row.cells.contains(&column.schema.key))
		});
		self.expect("rows", "every column, and only those", is_whole)?;
		let is_read = rows.iter().all(|row| {
			row.cells.get(&self.ids.label).is_ok_and(|label| {
				label.as_str().is_ok_and(|label| !label.is_empty())
			})
		});
		self.expect("rows", "text", is_read)?;
		self.checks.read("rows", || ask(None)).await?;
		self.checks.missing_parent("rows", || ask(None)).await
	}

	async fn finds(&self) -> Result {
		let rows = self.all().await?;
		let sought = rows
			.last()
			.ok_or_else(|| bevyhow!("give the mock a row"))?
			.clone();
		let label = sought.cells.get(&self.ids.label)?.clone();
		let ask = || {
			self.handle.find(
				self.table(),
				self.ids.label.clone(),
				label.clone(),
			)
		};
		let found = self.checks.ok("find", ask().await)?;
		self.expect("find", "one row", found == [sought])?;
		self.checks.read("find", ask).await?;
		let none = self.find("check nobody".into()).await?;
		self.expect("find", "want of a row", none.is_empty())
	}

	/// At the end, in order, once for each token.
	async fn appends(&self) -> Result {
		// 1. in order, whatever is left out empty
		let before = self.all().await?.len();
		let labels = ["check first", "check second", "check third"];
		let rows = labels
			.iter()
			.enumerate()
			.map(|(index, label)| self.cells(label, index as i64 + 1))
			.collect::<Vec<_>>();
		let token = CallToken::mint();
		let added = self.handle.append(self.table(), rows.clone(), token).await;
		let added = self.checks.ok("append", added)?;
		self.expect(
			"append",
			"rows in the order given",
			added.len() == rows.len()
				&& added.iter().zip(&rows).all(|(added, asked)| {
					asked.iter().all(|(column, value)| {
						added.cells.get(column).is_ok_and(|cell| {
							SharedTables::is_same(cell, value)
						})
					})
				}),
		)?;
		let all = self.all().await?;
		self.expect(
			"append",
			"rows at the end, as `rows` reads them",
			all.len() == before + rows.len() && all.ends_with(&added),
		)?;
		// 2. once
		self.checks
			.act(
				"append",
				self.handle.supports(SharedTableAbility::Keyed),
				|act, token| {
					let row = self.cells(&Self::label(act), 1);
					self.handle.append(self.table(), vec![row], token)
				},
				|act| {
					let found = self.find_act(act);
					Box::pin(async move { found.await?.len().xok() })
				},
			)
			.await
	}

	/// Nothing written as text becomes a formula, a number, a day or a choice.
	async fn text_stays_text(&self) -> Result {
		for text in [
			"=1+1",
			"+1",
			"-2",
			"@here",
			"'quoted",
			"0012",
			"1e5",
			"TRUE",
			"2027-01-02",
			" padded ",
			"two\nlines",
			"\"quoted\", with a comma",
		] {
			let row = Map::new([(self.ids.label.clone(), text)]);
			let added = self
				.handle
				.append(self.table(), vec![row], CallToken::mint())
				.await;
			let added = self.checks.ok("append", added)?;
			let [added] = added.as_slice() else {
				bevybail!("`append` answered {} rows of one", added.len());
			};
			self.expect_text("append", &added.cells, text)?;
			let found = self.find(text.into()).await?;
			let [found] = found.as_slice() else {
				bevybail!(
					"`append` wrote the text {text:?} and `find` met it {} \
					 times",
					found.len()
				);
			};
			self.expect_text("append", &found.cells, text)?;
			// and written over another
			let cells =
				Map::new([(self.ids.label.clone(), format!("{text}."))]);
			let row = found.reference.clone();
			let row = self.handle.update(self.table(), row, cells).await;
			let row = self.checks.ok("update", row)?;
			let cells = Map::new([(self.ids.label.clone(), text)]);
			let row =
				self.handle.update(self.table(), row.reference, cells).await;
			let row = self.checks.ok("update", row)?;
			self.expect_text("update", &row.cells, text)?;
			self.remove(row.reference).await?;
		}
		OK
	}

	/// A column there is none of, or the product works out, is refused and
	/// nothing written.
	async fn refuses_columns(&self) -> Result {
		let row = self.append("check columns", 1).await?;
		let before = self.all().await?;
		let columns = [Some("check no such column".into())]
			.into_iter()
			.chain([self.ids.computed.clone()])
			.flatten();
		for column in columns {
			let mut cells = self.cells("check refused", 2);
			cells.insert(column.clone(), 1i64);
			let appended = self
				.handle
				.append(self.table(), vec![cells.clone()], CallToken::mint())
				.await;
			let updated = self
				.handle
				.update(self.table(), row.reference.clone(), cells)
				.await;
			for (what, answer) in [
				("append", appended.map(drop)),
				("update", updated.map(drop)),
			] {
				let Err(err) = answer else {
					bevybail!("`{what}` wrote to `{column}`, which it cannot");
				};
				if self.ids.computed.as_ref() == Some(&column)
					&& !matches!(
						err.downcast_ref::<SharedTablesError>(),
						Some(SharedTablesError::NotWritable { .. })
					) {
					bevybail!(
						"`{what}` was given `{column}`, which is worked out, \
						 and answered no `NotWritable` but: {err}"
					);
				}
			}
			self.expect(
				"append",
				"table as it was where it is refused",
				self.all().await? == before,
			)?;
		}
		self.remove(row.reference).await
	}

	/// What a typed column holds is read as it was written.
	async fn types(&self) -> Result {
		let choice = self.ids.choice.as_ref().and_then(|(column, choices)| {
			choices.last().map(|choice| (column, choice.as_str()))
		});
		let day = self.ids.day.as_ref().map(|column| (column, "2027-02-28"));
		for (column, value) in choice.into_iter().chain(day) {
			let mut cells = self.cells("check types", 1);
			cells.insert(column.clone(), value);
			let row = self
				.handle
				.append(self.table(), vec![cells], CallToken::mint())
				.await;
			let row = self.checks.ok("append", row)?.remove(0);
			let is_same = |row: &SharedRow| {
				row.cells
					.get(column)
					.is_ok_and(|cell| *cell == Value::Str(value.into()))
			};
			self.expect("append", "typed cell", is_same(&row))?;
			let found = self.find("check types".into()).await?;
			self.expect(
				"find",
				"typed cell",
				found.len() == 1 && is_same(&found[0]),
			)?;
			self.remove(row.reference).await?;
		}
		OK
	}

	/// The cells named and no other, `Null` clearing one.
	async fn updates(&self) -> Result {
		let row = self.append("check update", 7).await?;
		let others = self.all_but("check update").await?;
		// 1. one cell
		let cells = Map::new([(self.ids.number.clone(), 8i64)]);
		let row = self.update(row.reference, cells).await?;
		self.expect(
			"update",
			"cell, the others left alone",
			self.is_row(&row, "check update", &Value::Int(8)),
		)?;
		// 2. the row it answers is the one there is
		let found = self.find("check update".into()).await?;
		self.expect(
			"update",
			"row as `find` reads it",
			found == [row.clone()],
		)?;
		// 3. cleared
		let cells = Map::new([(self.ids.number.clone(), Value::Null)]);
		let row = self.update(row.reference, cells).await?;
		self.expect(
			"update",
			"cell cleared by `Null`",
			self.is_row(&row, "check update", &Value::Null),
		)?;
		let now = self.all_but("check update").await?;
		self.expect(
			"update",
			"other rows left alone",
			Self::cells_of(&now) == Self::cells_of(&others),
		)?;
		self.remove(row.reference).await
	}

	/// The row of that key or a new one, two being refused.
	async fn upserts(&self) -> Result {
		let ask = |number| {
			self.handle.upsert(
				self.table(),
				self.ids.label.clone(),
				self.cells("check upsert", number),
			)
		};
		for number in [1, 2] {
			let row = self.checks.ok("upsert", ask(number).await)?;
			self.expect(
				"upsert",
				"cells",
				self.is_row(&row, "check upsert", &Value::Int(number)),
			)?;
			let found = self.find("check upsert".into()).await?;
			self.expect("upsert", "one row of the key", found == [row])?;
		}
		let twin = self.append("check upsert", 3).await?;
		let answer = ask(4).await;
		let is_refused = answer.is_err_and(|err| {
			matches!(
				err.downcast_ref::<SharedTablesError>(),
				Some(SharedTablesError::Ambiguous { count: 2, .. })
			)
		});
		self.expect("upsert", "refusal of a key two rows hold", is_refused)?;
		self.remove(twin.reference).await?;
		let last = self.find("check upsert".into()).await?.remove(0);
		self.remove(last.reference).await
	}

	/// That row alone, and it is not found again.
	async fn removes(&self) -> Result {
		let [first, second] = [
			self.append("check remove", 1).await?,
			self.append("check remain", 2).await?,
		];
		let others = self.all_but("check remove").await?;
		self.remove(first.reference.clone()).await?;
		let now = self.all().await?;
		self.expect(
			"remove",
			"other rows left alone",
			Self::cells_of(&now) == Self::cells_of(&others),
		)?;
		// asked of it again, where another may stand by now
		let again = self.handle.remove(self.table(), first.reference).await;
		if let Err(err) = again {
			self.expect(
				"remove",
				"`RowMoved` for a row that is gone",
				Self::is_moved(&err)
					|| err.downcast_ref::<ApiError>().is_some_and(|err| {
						err.failure.kind == ApiFailureKind::NotFound
					}),
			)?;
		}
		let now = self.all().await?;
		self.expect(
			"remove",
			"other rows left alone, asked for twice",
			Self::cells_of(&now) == Self::cells_of(&others),
		)?;
		let second = self.find(self.label_of(&second)?).await?.remove(0);
		self.remove(second.reference).await
	}

	/// A row a person moved is written where it is, or not at all.
	async fn meets_a_person(&self) -> Result {
		let is_stable = self.handle.supports(SharedTableAbility::StableRows);
		for (label, is_removed) in
			[("check moved", false), ("check moved too", true)]
		{
			let row = self.append(label, 1).await?;
			(self.ids.insert_first)(&format!("{label}, by a person"));
			let others = self.all_but(label).await?;
			let answer = match is_removed {
				true => self.handle.remove(self.table(), row.reference).await,
				false => self
					.handle
					.update(self.table(), row.reference, self.cells(label, 2))
					.await
					.map(drop),
			};
			let what = if is_removed { "remove" } else { "update" };
			match (is_stable, answer) {
				(true, answer) => self.checks.ok(what, answer)?,
				(false, Err(err)) if Self::is_moved(&err) => {}
				(false, Err(err)) => bevybail!(
					"`{what}` met a row that moved and answered no `RowMoved` \
					 but: {err}"
				),
				(false, Ok(())) => bevybail!(
					"`{what}` met a row that moved, and its product lacks \
					 `StableRows`"
				),
			}
			let now = self.all_but(label).await?;
			self.expect(
				what,
				"other rows left alone, one having moved",
				Self::cells_of(&now) == Self::cells_of(&others),
			)?;
		}
		OK
	}

	/// A change whose reply is lost or malformed is done, or says that it may
	/// be.
	async fn settles(&self) -> Result {
		let rows = Arc::new(Mutex::new(HashMap::<usize, RowRef>::default()));
		let row_none = RowRef::parse("none")?;
		let row_of = |act: usize| {
			let rows = rows.lock().unwrap_or_else(PoisonError::into_inner);
			// one never made ready is found by nothing
			rows.get(&act).cloned().unwrap_or_else(|| row_none.clone())
		};
		let ready = |act| -> Reply {
			let row = self.cells(&Self::label(act), 1);
			let added =
				self.handle
					.append(self.table(), vec![row], CallToken::mint());
			let rows = rows.clone();
			Box::pin(async move {
				let row = added.await?.remove(0).reference;
				rows.lock()
					.unwrap_or_else(PoisonError::into_inner)
					.insert(act, row);
				OK
			})
		};
		let number = self.ids.number.clone();
		self.checks
			.settles(
				"update",
				ready,
				|act| {
					let cells = Map::new([(number.clone(), 9i64)]);
					self.handle.update(self.table(), row_of(act), cells)
				},
				|act| {
					let number = number.clone();
					let found = self.find_act(act);
					Box::pin(async move {
						found
							.await?
							.iter()
							.any(|row| {
								row.cells.get(&number).is_ok_and(|cell| {
									SharedTables::is_same(cell, &Value::Int(9))
								})
							})
							.xok()
					})
				},
			)
			.await?;
		self.checks
			.settles(
				"remove",
				ready,
				|act| self.handle.remove(self.table(), row_of(act)),
				|act| {
					let found = self.find_act(act);
					Box::pin(async move { found.await?.is_empty().xok() })
				},
			)
			.await
	}

	// ---- what the steps are made of ----

	fn label(act: usize) -> SmolStr { format!("check act {act}").into() }

	fn label_of(&self, row: &SharedRow) -> Result<SmolStr> {
		row.cells
			.get(&self.ids.label)?
			.as_str()?
			.xmap(SmolStr::new)
			.xok()
	}

	async fn all(&self) -> Result<Vec<SharedRow>> {
		self.checks
			.listing("rows", |page| self.handle.rows(self.table(), page))
			.await
	}

	/// Every row but those of `label`.
	async fn all_but(&self, label: &str) -> Result<Vec<SharedRow>> {
		let mut rows = self.all().await?;
		rows.retain(|row| self.label_of(row).is_ok_and(|found| found != label));
		rows.xok()
	}

	fn cells_of(rows: &[SharedRow]) -> Vec<&Map> {
		rows.iter().map(|row| &row.cells).collect()
	}

	async fn find(&self, label: SmolStr) -> Result<Vec<SharedRow>> {
		let found = self
			.handle
			.find(self.table(), self.ids.label.clone(), Value::Str(label))
			.await;
		self.checks.ok("find", found)
	}

	/// The rows an act of the suite's made.
	fn find_act(&self, act: usize) -> Reply<Vec<SharedRow>> {
		self.handle.find(
			self.table(),
			self.ids.label.clone(),
			Value::Str(Self::label(act)),
		)
	}

	async fn append(&self, label: &str, number: i64) -> Result<SharedRow> {
		let rows = vec![self.cells(label, number)];
		let token = CallToken::mint();
		let added = self.handle.append(self.table(), rows, token).await;
		self.checks
			.ok("append", added)?
			.pop()
			.ok_or_else(|| bevyhow!("`append` answered no row"))
	}

	async fn update(&self, row: RowRef, cells: Map) -> Result<SharedRow> {
		let row = self.handle.update(self.table(), row, cells).await;
		self.checks.ok("update", row)
	}

	async fn remove(&self, row: RowRef) -> Result {
		let answer = self.handle.remove(self.table(), row).await;
		self.checks.ok("remove", answer)
	}

	fn is_row(&self, row: &SharedRow, label: &str, number: &Value) -> bool {
		self.label_of(row).is_ok_and(|found| found == label)
			&& row
				.cells
				.get(&self.ids.number)
				.is_ok_and(|cell| SharedTables::is_same(cell, number))
	}

	fn is_moved(err: &BevyError) -> bool {
		matches!(
			err.downcast_ref::<SharedTablesError>(),
			Some(SharedTablesError::RowMoved { .. })
		)
	}

	fn expect_text(&self, what: &str, cells: &Map, text: &str) -> Result {
		let cell = cells.get(&self.ids.label)?;
		match *cell == Value::Str(text.into()) {
			true => OK,
			false => {
				bevybail!("`{what}` made {cell:?} of the text {text:?}")
			}
		}
	}

	fn expect(&self, what: &str, field: &str, holds: bool) -> Result {
		match holds {
			true => OK,
			false => bevybail!("`{what}` did not give its {field}"),
		}
	}
}
