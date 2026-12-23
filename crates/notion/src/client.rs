//! [`NotionClient`], the API as one account asks it.
use crate::board::*;
use crate::column::*;
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// What [`Notion`] asks through, shared by its contracts, its feeds and its
/// hook.
#[derive(Debug, Clone)]
pub(crate) struct NotionClient {
	pub api: ApiClient,
	/// The account's name, for describing it.
	pub account: SmolStr,
	pub picks: PropertyPicks,
	/// The data sources the tag names.
	pub sources: Vec<SmolStr>,
}

impl ProductProvider for NotionClient {
	fn id(&self) -> &'static str { Notion::ID }
	fn describe(&self) -> String { format!("notion as `{}`", self.account) }
}

/// The pages of a data source to ask for.
#[derive(Debug, Clone)]
pub(crate) struct PageQuery {
	pub source: SmolStr,
	/// The properties to answer, by name.
	pub properties: Vec<SmolStr>,
	/// Conditions that all hold.
	pub filters: Vec<Json>,
	pub time: PageTime,
}

impl NotionClient {
	/// The most a page of anything holds.
	const PAGE: usize = 100;
	/// The most properties one request names.
	const PROPERTIES: usize = 100;
	/// From how many of them a page may leave some out, by
	/// [its limits](https://developers.notion.com/reference/retrieve-a-page#limits).
	const INLINE: usize = 25;

	/// Ask for what is only read, or lands on the same however often it is
	/// sent.
	pub async fn ask<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// `None` for what is not there.
	pub fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			answer => answer.map(Some),
		}
	}

	/// Every page of what is listed with a `GET`.
	async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
	) -> Result<Vec<T>> {
		self.listed(action, path).await?.0.xok()
	}

	/// [`Self::all`], with what the last page says of the property listed.
	async fn listed<T: DeserializeOwned>(
		&self,
		action: &'static str,
		path: &str,
	) -> Result<(Vec<T>, Json)> {
		let mut items = Vec::new();
		let mut cursor = None::<SmolStr>;
		loop {
			let mut request = Request::get(path)
				.with_param("page_size", &Self::PAGE.to_string());
			if let Some(cursor) = &cursor {
				request = request.with_param("start_cursor", cursor);
			}
			let list = self.ask::<WireList<T>>(action, request).await?;
			items.extend(list.results);
			match list.next_cursor.filter(|_| list.has_more) {
				Some(next) => cursor = Some(next),
				None => return (items, list.property_item).xok(),
			}
		}
	}

	// ---- data sources ----

	/// Every data source the account reaches, by
	/// [search](https://developers.notion.com/reference/post-search), and those
	/// the tag names, which a search may not have come to yet.
	pub async fn all_sources(&self) -> Result<Vec<WireSource>> {
		let mut sources = Vec::<WireSource>::new();
		let mut cursor = None::<SmolStr>;
		loop {
			let mut body = json!({
				"filter": { "property": "object", "value": "data_source" },
				"page_size": Self::PAGE,
			});
			if let Some(cursor) = &cursor {
				body["start_cursor"] = cursor.as_str().into();
			}
			let request = Request::post("search").with_json_body(&body)?;
			let list = self
				.ask::<WireList<WireSource>>("search data sources", request)
				.await?;
			for source in list.results {
				if !sources.iter().any(|known| known.id == source.id) {
					sources.push(source);
				}
			}
			match list.next_cursor.filter(|_| list.has_more) {
				Some(next) => cursor = Some(next),
				None => break,
			}
		}
		for named in &self.sources {
			if !sources
				.iter()
				.any(|known| NotionId::is_same(&known.id, named))
			{
				sources.push(self.source(named).await?);
			}
		}
		sources.xok()
	}

	/// By
	/// [retrieve a data source](https://developers.notion.com/reference/retrieve-a-data-source).
	pub async fn source(&self, source: &str) -> Result<WireSource> {
		let source = NotionId::check("data source", source)?;
		self.ask(
			"read data source",
			Request::get(format!("data_sources/{source}")),
		)
		.await
	}

	// ---- pages ----

	/// `request` naming the properties to answer.
	fn with_properties(
		request: Request,
		properties: &[SmolStr],
	) -> Result<Request> {
		if properties.len() > Self::PROPERTIES {
			bevybail!(
				"the data source has {} properties, and Notion answers {} at \
				 once",
				properties.len(),
				Self::PROPERTIES
			);
		}
		properties
			.iter()
			.fold(request, |request, name| {
				request.with_param("filter_properties", name)
			})
			.xok()
	}

	/// The conditions of `query`, and that its time is of or after `since`.
	fn filter(query: &PageQuery, since: Option<Timestamp>) -> Option<Json> {
		let name = query.time.name();
		let mut filters = query.filters.clone();
		if let Some(since) = since {
			filters.push(json!({
				"timestamp": name,
				name: { "on_or_after": since.format_iso8601_secs() },
			}));
		}
		(!filters.is_empty()).then(|| json!({ "and": filters }))
	}

	/// One answer of
	/// [query a data source](https://developers.notion.com/reference/query-a-data-source).
	async fn query(
		&self,
		query: &PageQuery,
		direction: &str,
		filter: &Option<Json>,
		cursor: Option<SmolStr>,
	) -> Result<WireList<WirePage>> {
		let source = NotionId::check("data source", &query.source)?;
		let mut body = json!({
			"page_size": Self::PAGE,
			// a wiki holds other data sources as well
			"result_type": "page",
			"sorts": [{
				"timestamp": query.time.name(),
				"direction": direction,
			}],
		});
		if let Some(filter) = filter {
			body["filter"] = filter.clone();
		}
		if let Some(cursor) = cursor {
			body["start_cursor"] = cursor.as_str().into();
		}
		let request = Request::post(format!("data_sources/{source}/query"));
		let request = Self::with_properties(request, &query.properties)?
			.with_json_body(&body)?;
		self.ask("query data source", request).await
	}

	/// The first pages of `query` of or after `since`, in the order of its
	/// time, and where to ask from next.
	///
	/// It goes on by that time in place of Notion's own cursor, which reaches
	/// no further than 10,000. A time is a whole minute, so what is answered
	/// ends with one: those of the last are left for the next to begin with,
	/// and one that fills a page is read to its end.
	///
	/// # Errors
	/// Errors where a single minute has more than a query reaches.
	pub async fn pages(
		&self,
		query: &PageQuery,
		since: Option<Timestamp>,
	) -> Result<(Vec<WirePage>, Option<Timestamp>)> {
		let filter = Self::filter(query, since);
		let mut pages = Vec::new();
		let mut cursor = None;
		loop {
			let list = self.query(query, "ascending", &filter, cursor).await?;
			let is_cut_short = list.is_cut_short();
			pages.extend(list.results);
			if !list.has_more && !is_cut_short {
				return (pages, None).xok();
			}
			// up to the last minute, where another is before it
			if let (Some(first), Some(last)) = (pages.first(), pages.last()) {
				let last = query.time.of(last)?;
				if query.time.of(first)? < last {
					let mut whole = Vec::with_capacity(pages.len());
					for page in pages {
						if query.time.of(&page)? < last {
							whole.push(page);
						}
					}
					return (whole, Some(last)).xok();
				}
			}
			cursor = list.next_cursor.filter(|_| list.has_more);
			if cursor.is_none() {
				bevybail!(
					"more than 10,000 pages of the data source `{}` are of \
					 one minute, which is as many as Notion answers",
					query.source
				);
			}
		}
	}

	/// Every page of the last minute of `query`, of or after `since`.
	pub async fn newest(
		&self,
		query: &PageQuery,
		since: Option<Timestamp>,
	) -> Result<Vec<WirePage>> {
		let filter = Self::filter(query, since);
		let mut newest = Vec::<WirePage>::new();
		let mut cursor = None;
		loop {
			let list = self.query(query, "descending", &filter, cursor).await?;
			for page in list.results {
				if let Some(first) = newest.first()
					&& query.time.of(first)? != query.time.of(&page)?
				{
					return newest.xok();
				}
				newest.push(page);
			}
			cursor = list.next_cursor.filter(|_| list.has_more);
			if cursor.is_none() {
				return newest.xok();
			}
		}
	}

	/// The page of this id in `source`, `None` where it is of another or in
	/// the trash.
	pub async fn page(
		&self,
		source: &str,
		page: &str,
	) -> Result<Option<WirePage>> {
		match Self::found(self.any_page(page).await)? {
			Some(page) if !page.in_trash && Self::is_of(&page, source) => {
				page.xsome()
			}
			_ => None,
		}
		.xok()
	}

	/// By
	/// [retrieve a page](https://developers.notion.com/reference/retrieve-a-page),
	/// whichever it is of.
	pub async fn any_page(&self, page: &str) -> Result<WirePage> {
		let page = NotionId::check("page", page)?;
		let page = self
			.ask("read page", Request::get(format!("pages/{page}")))
			.await?;
		self.completed(page).await
	}

	pub fn is_of(page: &WirePage, source: &str) -> bool {
		page.parent
			.data_source_id
			.as_ref()
			.is_some_and(|parent| NotionId::is_same(parent, source))
	}

	/// What `page` holds with nothing left out, each value longer than a page
	/// answers read by itself, and what is worked out where a relation is cut
	/// short, by
	/// [retrieve a page property item](https://developers.notion.com/reference/retrieve-a-page-property).
	pub async fn completed(&self, mut page: WirePage) -> Result<WirePage> {
		let id = page.id.clone();
		let is_cut = page
			.properties
			.values()
			.any(|value| value["has_more"] == true);
		for value in page.properties.values_mut() {
			let kind = value["type"].as_str().unwrap_or_default().to_string();
			let held = &value[&kind];
			let len = |list: &Json| list.as_array().map_or(0, Vec::len);
			let is_whole = match kind.as_str() {
				"relation" => value["has_more"] != true,
				"people" => len(held) < Self::INLINE,
				"rollup" => !is_cut && len(&held["array"]) < Self::INLINE,
				"formula" => !is_cut,
				"title" | "rich_text" => {
					held.as_array()
						.into_iter()
						.flatten()
						.filter(|piece| piece["type"] == "mention")
						.count() < Self::INLINE
				}
				_ => true,
			};
			if is_whole {
				continue;
			}
			let property = value["id"].as_str().unwrap_or_default();
			let path = format!("pages/{id}/properties/{property}");
			// a formula is one item, whatever it is worked out from
			if kind == "formula" {
				let mut item = self
					.ask::<Json>("read page property", Request::get(path))
					.await?;
				value[&kind] = item[&kind].take();
				continue;
			}
			let (items, mut said) =
				self.listed::<Json>("read page property", &path).await?;
			match kind.as_str() {
				"rollup" if value[&kind]["type"] == "array" => {
					value[&kind]["array"] = items
						.into_iter()
						.map(Self::rolled)
						.collect::<Vec<_>>()
						.into();
				}
				// a number or a date, worked out by the last page
				"rollup" => value[&kind] = said[&kind].take(),
				_ => {
					value[&kind] = items
						.into_iter()
						.map(|mut item| item[&kind].take())
						.collect::<Vec<_>>()
						.into();
				}
			}
		}
		page.xok()
	}

	/// An item of a rollup as a page holds one. A property item of text,
	/// people or a relation holds one of them, not a list.
	fn rolled(mut item: Json) -> Json {
		let kind = item["type"].as_str().unwrap_or_default().to_string();
		if matches!(
			kind.as_str(),
			"title" | "rich_text" | "people" | "relation"
		) && item[&kind].is_object()
		{
			let one = item[&kind].take();
			item[&kind] = json!([one]);
		}
		item
	}

	/// By [create a page](https://developers.notion.com/reference/post-page),
	/// `children` being its blocks.
	///
	/// Notion keeps no key for one, so a lost answer leaves it unknown.
	pub async fn create_page(
		&self,
		source: &str,
		properties: Json,
		children: Vec<Json>,
	) -> Result<WirePage> {
		let mut body = json!({
			"parent": {
				"type": "data_source_id",
				"data_source_id": NotionId::check("data source", source)?,
			},
			"properties": properties,
		});
		if !children.is_empty() {
			body["children"] = children.into();
		}
		let page = self
			.api
			.send(
				"create page",
				Request::post("pages").with_json_body(&body)?,
				Resend::Once {
					look: "look for it among the newest of the data source",
				},
			)
			.await?
			.json::<WirePage>()?;
		self.settled(page).await.xok()
	}

	/// By [update page](https://developers.notion.com/reference/patch-page),
	/// which lands on the same however often it is asked.
	pub async fn update_page(
		&self,
		page: &str,
		body: Json,
	) -> Result<WirePage> {
		let id = NotionId::check("page", page)?;
		let answer = self
			.api
			.send(
				"update page",
				Request::patch(format!("pages/{id}")).with_json_body(&body)?,
				Resend::Safe,
			)
			.await?;
		match answer.json::<WirePage>() {
			Ok(page) => self.settled(page).await.xok(),
			// it was done, so what it came to is asked for
			Err(_) => self.any_page(&id).await,
		}
	}

	/// [`Self::completed`] of a page just written, which is answered as it came
	/// where the rest will not read, having been written all the same.
	async fn settled(&self, page: WirePage) -> WirePage {
		match self.completed(page.clone()).await {
			Ok(page) => page,
			Err(err) => {
				warn!("part of the page `{}` did not read: {err}", page.id);
				page
			}
		}
	}

	/// The lines of what is written on a page, by
	/// [retrieve block children](https://developers.notion.com/reference/get-block-children),
	/// each block before those within it. Another page within it is its own.
	pub fn lines(&self, block: SmolStr) -> Reply<Vec<String>> {
		let this = self.clone();
		Box::pin(async move {
			let mut lines = Vec::new();
			let blocks = this
				.all::<Json>(
					"read page body",
					&format!("blocks/{block}/children"),
				)
				.await?;
			for block in blocks {
				let kind = block["type"].as_str().unwrap_or_default();
				let held = &block[kind];
				let text = |pieces: &Json| PropertyColumn::words(pieces);
				if held["rich_text"].is_array() {
					lines.push(text(&held["rich_text"]));
				} else if let Some(cells) = held["cells"].as_array() {
					let cells = cells.iter().map(text).collect::<Vec<_>>();
					lines.push(cells.join("\t"));
				}
				if block["has_children"] == true
					&& !matches!(kind, "child_page" | "child_database")
					&& let Some(id) = block["id"].as_str()
				{
					let id = NotionId::check("block", id)?;
					lines.extend(this.lines(id).await?);
				}
			}
			lines.xok()
		})
	}

	// ---- people ----

	/// By [list all users](https://developers.notion.com/reference/get-users).
	pub async fn users(&self) -> Result<Vec<Json>> {
		self.all("list users", "users").await
	}
}
