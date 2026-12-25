//! [`SiteRows`], what a page lists alike, and what each of them says.
use super::site_name::SiteSighting;
use crate::prelude::*;
use beet::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// What a site lists alike, ie the rows of an inbox, and where each says what.
///
/// Read by one [`PageFunction`], the site's own selectors its arguments, so
/// they are kept with its [`SiteName`]s and nowhere else.
///
/// ```
/// # use beet_adapters_core::prelude::*;
/// let rows = SiteRows::new("inbox row", ["[data-row]"], [
/// 	SiteField::new("id", [SiteSpot::attribute("a", "href")]),
/// 	SiteField::new("unread", [SiteSpot::text("&.unread")]).optional(),
/// ]);
/// assert_eq!(rows.name, "inbox row");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteRows {
	/// What an error calls one, ie `inbox row`.
	pub name: &'static str,
	/// The css selectors of a row, the first matching anything being used.
	pub selectors: Vec<&'static str>,
	pub fields: Vec<SiteField>,
}

/// Something a row says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteField {
	pub name: &'static str,
	/// Where it is, the first holding it being read.
	pub spots: Vec<SiteSpot>,
	/// Whether every row has it. One without is waited for, and where no row
	/// has it the site has changed.
	pub required: bool,
}

/// A place within a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SiteSpot {
	/// A css selector of what is within the row, one after a `&` being of the
	/// row itself.
	pub selector: &'static str,
	/// The attribute read, the text where there is none.
	pub attribute: Option<&'static str>,
}

/// What one row said, by the names of its [`SiteField`]s.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteRow(BTreeMap<SmolStr, Vec<SmolStr>>);

/// Rows a site shows a few at a time.
#[derive(Clone)]
pub struct SiteList {
	pub rows: SiteRows,
	/// What tells each row from the others, for as long as it is listed.
	pub keys: Arc<dyn Fn(&[SiteRow]) -> Vec<SmolStr> + Send + Sync>,
	/// What the page shows in place of any row, `None` where it always has one.
	pub none: Option<SiteName>,
	/// How the page is made to show further rows.
	pub more: SiteMore,
	/// Whether it is read from its last row back, as a thread is from the
	/// newest thing said.
	pub from_end: bool,
}

/// How a page is made to show further rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteMore {
	/// The row at its end is scrolled to, further ones joining past it.
	Scroll,
	/// `next` is pressed, further rows joining these or taking their place.
	Press {
		/// Nothing that cannot be pressed, ie `button:not([disabled])`.
		next: SiteName,
		/// What the last page shows, ie the same button disabled, or whatever
		/// says that everything fits on one. A page with
		/// neither is a site that changed, never a list that ended.
		last: SiteName,
	},
}

impl SiteRows {
	/// Rows an error calls `name`, matched by the first of `selectors` that
	/// matches any.
	pub fn new(
		name: &'static str,
		selectors: impl IntoIterator<Item = &'static str>,
		fields: impl IntoIterator<Item = SiteField>,
	) -> Self {
		Self {
			name,
			selectors: selectors.into_iter().collect(),
			fields: fields.into_iter().collect(),
		}
	}

	/// Reads every row there is.
	const READ: PageFunction = PageFunction::new(
		"beet-adapters/read-rows",
		"function(rows, fields){
		const within = (row, selector) => {
			if (!selector.startsWith('&')) return [...row.querySelectorAll(selector)];
			const own = selector.slice(1);
			return own === '' || row.matches(own) ? [row] : [];
		};
		const read = (row, [selector, attribute]) => within(row, selector)
			.map((node) => attribute === null ? (node.innerText ?? node.textContent) : node.getAttribute(attribute))
			.filter((held) => held !== null)
			.map((held) => held.trim());
		const found = rows.map((row) => [...document.querySelectorAll(row)]).find((found) => found.length) ?? [];
		return found.map((row) => Object.fromEntries(fields
			.map(([name, spots]) => [name, spots.map((spot) => read(row, spot)).find((held) => held.length)])
			.filter(([, held]) => held)));
	}",
	);
	/// Brings the first row or the last into view, telling whatever scrolls
	/// around it, which a browser does not of a tab behind another.
	const SCROLL: PageFunction = PageFunction::new(
		"beet-adapters/scroll-rows",
		"function(rows, isFirst){
		const found = rows.map((row) => [...document.querySelectorAll(row)]).find((found) => found.length) ?? [];
		const row = isFirst ? found[0] : found.at(-1);
		if (!row) return;
		row.scrollIntoView({ block: isFirst ? 'start' : 'end', behavior: 'instant' });
		for (let around = row.parentElement; around; around = around.parentElement)
			if (around.scrollHeight > around.clientHeight) around.dispatchEvent(new Event('scroll'));
		document.dispatchEvent(new Event('scroll', { bubbles: true }));
	}",
	);
	/// What the core asks of a page.
	pub(crate) const FUNCTIONS: [PageFunction; 2] = [Self::READ, Self::SCROLL];

	fn selectors(&self) -> Value {
		self.selectors
			.iter()
			.map(|selector| Value::from(*selector))
			.collect::<Vec<_>>()
			.into()
	}

	fn fields(&self) -> Value {
		self.fields
			.iter()
			.map(|field| {
				let spots = field
					.spots
					.iter()
					.map(|spot| {
						Value::from(vec![
							Value::from(spot.selector),
							spot.attribute.map_or(Value::Null, Value::from),
						])
					})
					.collect::<Vec<_>>();
				Value::from(vec![Value::from(field.name), spots.into()])
			})
			.collect::<Vec<_>>()
			.into()
	}
}

impl SiteField {
	/// What a row says in the first of `spots` that holds anything.
	pub fn new(
		name: &'static str,
		spots: impl IntoIterator<Item = SiteSpot>,
	) -> Self {
		Self {
			name,
			spots: spots.into_iter().collect(),
			required: true,
		}
	}
	/// Not said by every row.
	pub fn optional(mut self) -> Self {
		self.required = false;
		self
	}
}

impl SiteSpot {
	/// The text of what `selector` matches.
	pub const fn text(selector: &'static str) -> Self {
		Self {
			selector,
			attribute: None,
		}
	}
	/// An attribute of what `selector` matches.
	pub const fn attribute(
		selector: &'static str,
		attribute: &'static str,
	) -> Self {
		Self {
			selector,
			attribute: Some(attribute),
		}
	}
}

impl SiteRow {
	/// What it says by this name, the first where it says several.
	pub fn get(&self, name: &str) -> Option<&str> {
		self.all(name).first().map(SmolStr::as_str)
	}
	/// [`get`](Self::get), nothing being empty.
	pub fn text(&self, name: &str) -> &str {
		self.get(name).unwrap_or_default()
	}
	/// Everything it says by this name.
	pub fn all(&self, name: &str) -> &[SmolStr] {
		self.0.get(name).map(Vec::as_slice).unwrap_or_default()
	}
	/// Whether it says anything by this name, ie a flag.
	pub fn has(&self, name: &str) -> bool { self.0.contains_key(name) }
}

impl SitePages {
	/// The rows `page` holds now, however few and whatever they lack.
	///
	/// # Errors
	/// Errors where the page cannot be asked.
	pub async fn read_rows(
		&self,
		page: &Page,
		rows: &SiteRows,
	) -> Result<Vec<SiteRow>> {
		let args = vec![rows.selectors(), rows.fields()];
		page.call(Self::realm(page), SiteRows::READ, args)
			.await?
			.into_serde::<Vec<SiteRow>>()
	}

	/// The rows `page` holds once each has all it is to have, `None` until then.
	/// At the `last` look one that lacks something is answered as it is, for
	/// its caller to tell of by itself, unless every one of them does.
	async fn whole_rows(
		&self,
		page: &Page,
		rows: &SiteRows,
		last: bool,
	) -> Result<Option<Vec<SiteRow>>> {
		let read = self.read_rows(page, rows).await?;
		if read.is_empty() {
			return None.xok();
		}
		let required = || rows.fields.iter().filter(|field| field.required);
		let is_whole =
			required().all(|field| read.iter().all(|row| row.has(field.name)));
		if is_whole {
			return read.xsome().xok();
		}
		if !last {
			return None.xok();
		}
		match required()
			.find(|field| !read.iter().any(|row| row.has(field.name)))
		{
			Some(field) => {
				Err(self
					.changed(format!("{} of each {}", field.name, rows.name)))
			}
			None => read.xsome().xok(),
		}
	}

	/// The rows of `page`, waited for as long as it waits, none only where it
	/// shows `none`.
	///
	/// One may lack what is [`required`](SiteField::required) of it where
	/// others do not.
	///
	/// # Errors
	/// Errors as [`find`](Self::find) does where neither shows, or no row has
	/// what every one is to.
	pub async fn find_rows(
		&self,
		page: &Page,
		rows: &SiteRows,
		none: Option<&SiteName>,
	) -> Result<Vec<SiteRow>> {
		let start = Instant::now();
		loop {
			let is_last = start.elapsed() >= page.timeout();
			let stopped = match self.whole_rows(page, rows, is_last).await {
				Ok(Some(read)) => return read.xok(),
				Ok(None) => self.changed(rows.name),
				Err(err) if BrowserError::is_stale(&err) => err,
				Err(err) => return Err(err),
			};
			if let Some(none) = none
				&& self.shows(page, none).await?
			{
				return Vec::new().xok();
			}
			self.pass_gates(page).await?;
			if is_last {
				return Err(stopped);
			}
			time_ext::sleep(poll_ext::DEFAULT_INTERVAL).await;
		}
	}

	/// The rows past the one of key `after`, all the page shows without one,
	/// the page made to show further rows until there are some. Empty where the
	/// list has no more.
	///
	/// # Errors
	/// Errors with [`CursorExpired`](ApiFailureKind::CursorExpired) where the
	/// whole list holds none of that key.
	pub async fn rows_past(
		&self,
		page: &Page,
		list: &SiteList,
		after: Option<&str>,
	) -> Result<Vec<SiteRow>> {
		let mut rows =
			self.find_rows(page, &list.rows, list.none.as_ref()).await?;
		let Some(after) = after else {
			return rows.xok();
		};
		let mut is_found = false;
		loop {
			let place = (list.keys)(&rows).iter().position(|key| key == after);
			let past = match (place, list.from_end) {
				(Some(place), true) => rows.drain(..place).collect(),
				(Some(place), false) => rows.split_off(place + 1),
				// the page after the one it was last on
				(None, _) if is_found => core::mem::take(&mut rows),
				(None, _) => Vec::new(),
			};
			if !past.is_empty() {
				return past.xok();
			}
			is_found |= place.is_some();
			match self.further(page, list).await? {
				Some(further) => rows = further,
				None if is_found => return Vec::new().xok(),
				None => {
					return Err(self.failure(
						"list",
						ApiFailureKind::CursorExpired,
						format!("no {} is where the last page ended", {
							list.rows.name
						}),
					));
				}
			}
		}
	}

	/// The rows once the page shows others, `None` where it has no more: where
	/// it says so, or once it was scrolled to its end and showed none for as
	/// long as it waits.
	async fn further(
		&self,
		page: &Page,
		list: &SiteList,
	) -> Result<Option<Vec<SiteRow>>> {
		let held = (list.keys)(&self.read_rows(page, &list.rows).await?);
		match &list.more {
			SiteMore::Press { next, last } => {
				match self.next_button(page, next, last).await? {
					Some(next) => next.click().await?,
					None => return None.xok(),
				}
			}
			SiteMore::Scroll => {
				let args = vec![list.rows.selectors(), list.from_end.into()];
				page.call(Self::realm(page), SiteRows::SCROLL, args).await?;
			}
		}
		let start = Instant::now();
		loop {
			let is_last = start.elapsed() >= page.timeout();
			match self.whole_rows(page, &list.rows, is_last).await {
				Ok(Some(rows)) if (list.keys)(&rows) != held => {
					return rows.xsome().xok();
				}
				Ok(_) => {}
				Err(err) if BrowserError::is_stale(&err) => {}
				Err(err) => return Err(err),
			}
			if is_last {
				self.pass_gates(page).await?;
				return match &list.more {
					SiteMore::Press { next, .. } => Err(self.changed(format!(
						"further {}s once the {next} is pressed",
						list.rows.name
					))),
					SiteMore::Scroll => None.xok(),
				};
			}
			time_ext::sleep(poll_ext::DEFAULT_INTERVAL).await;
		}
	}

	/// How long the last page shows that it is before it is believed, since a
	/// button may be disabled while its page loads.
	const REST: Duration = Duration::from_secs(1);

	/// What leads to the next page, `None` on the last.
	async fn next_button(
		&self,
		page: &Page,
		next: &SiteName,
		last: &SiteName,
	) -> Result<Option<WebElement>> {
		let start = Instant::now();
		let mut rested = None::<Instant>;
		loop {
			let is_last = start.elapsed() >= page.timeout();
			match next.look(page).await? {
				SiteSighting::One(next) => return next.xsome().xok(),
				SiteSighting::Several(count) if is_last => {
					return Err(
						self.changed(format!("{next} alone, but {count}"))
					);
				}
				SiteSighting::Nothing if self.shows(page, last).await? => {
					let since = *rested.get_or_insert_with(Instant::now);
					if is_last || since.elapsed() >= Self::REST {
						return None.xok();
					}
				}
				SiteSighting::Nothing if is_last => {
					return Err(self.changed(format!("{next}, or {last}")));
				}
				_ => {}
			}
			time_ext::sleep(poll_ext::DEFAULT_INTERVAL).await;
		}
	}
}
