//! [`GraphApi`], Microsoft Graph as every product here asks it.
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The requests more than one product makes, or one product more than once.
#[derive(Clone)]
pub(crate) struct GraphApi {
	pub api: ApiClient,
}

/// One page of anything Graph lists
/// ([Paging](https://learn.microsoft.com/en-us/graph/paging)).
#[derive(Debug, Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
pub(crate) struct GraphPage<T> {
	pub value: Vec<T>,
	/// The whole url of the next page, `None` on the last.
	#[serde(rename = "@odata.nextLink")]
	pub next: Option<SmolStr>,
	/// On the last page of a delta query, the whole url to ask from next time.
	#[cfg(any(
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	#[serde(rename = "@odata.deltaLink")]
	pub delta: Option<SmolStr>,
}

/// Whatever is listed only to learn its id.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct GraphId {
	pub id: SmolStr,
}

impl GraphApi {
	/// How many requests may be waiting together, which is how many Graph lets
	/// one app make of one mailbox
	/// ([Throttling limits](https://learn.microsoft.com/en-us/graph/throttling-limits#outlook-service-limits)).
	#[cfg(any(
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	pub const AT_ONCE: usize = 4;
	/// Has an item keep its id when it moves
	/// ([Immutable identifiers](https://learn.microsoft.com/en-us/graph/outlook-immutable-id)).
	#[cfg(any(feature = "outlook", feature = "outlook_calendar"))]
	const IMMUTABLE: &'static str = r#"IdType="ImmutableId""#;

	/// For a product kept in a mailbox, ie mail or a calendar: ids that do not
	/// change, at a mailbox's pace of 10,000 requests in ten minutes.
	#[cfg(any(feature = "outlook", feature = "outlook_calendar"))]
	pub fn mailbox(mount: &ProductMount) -> Result<Self> {
		let api = mount
			.api(
				Url::parse(MicrosoftAccount::GRAPH)?,
				Audience::Account,
				MicrosoftReader,
			)?
			.with_header("Prefer", Self::IMMUTABLE);
		Self {
			api: mount.paced(api, Pace {
				at_once: Self::AT_ONCE as u32,
				per_minute: 1_000,
				..Pace::UNLIMITED
			})?,
		}
		.xok()
	}

	/// For Teams, a value Graph has added since being named as what it is
	/// ([Members added to evolvable enumerations](https://learn.microsoft.com/en-us/graph/best-practices-concept#handling-future-members-in-evolvable-enumerations)).
	/// Every limit it publishes is of one chat, one person or a whole
	/// organization
	/// ([Throttling limits](https://learn.microsoft.com/en-us/graph/throttling-limits#microsoft-teams-service-limits)),
	/// so a pace only keeps one tag from taking an organization's.
	#[cfg(feature = "microsoft_teams")]
	pub fn teams(mount: &ProductMount) -> Result<Self> {
		let api = mount
			.api(
				Url::parse(MicrosoftAccount::GRAPH)?,
				Audience::Account,
				MicrosoftReader,
			)?
			.with_header("Prefer", "include-unknown-enum-members");
		Self {
			api: mount.paced(api, Pace {
				at_once: Self::AT_ONCE as u32,
				per_minute: 300,
				..Pace::UNLIMITED
			})?,
		}
		.xok()
	}

	/// For the files of a drive, short of the 3,000 requests one person may make
	/// in five minutes
	/// ([Avoid getting throttled](https://learn.microsoft.com/en-us/sharepoint/dev/general-development/how-to-avoid-getting-throttled-or-blocked-in-sharepoint-online)).
	#[cfg(feature = "onedrive")]
	pub fn drive(mount: &ProductMount) -> Result<Self> {
		let api = mount.api(
			Url::parse(MicrosoftAccount::GRAPH)?,
			Audience::Account,
			MicrosoftReader,
		)?;
		Self {
			api: mount.paced(api, Pace {
				at_once: Self::AT_ONCE as u32,
				per_minute: 500,
				..Pace::UNLIMITED
			})?,
		}
		.xok()
	}

	/// For one workbook, whose requests are to come one after another
	/// ([Best practices](https://learn.microsoft.com/en-us/graph/workbook-best-practice)),
	/// far short of the 1,500 in ten seconds an organization has
	/// ([Throttling limits](https://learn.microsoft.com/en-us/graph/throttling-limits#excel-service-limits)).
	#[cfg(feature = "excel")]
	pub fn workbook(mount: &ProductMount) -> Result<Self> {
		let api = mount.api(
			Url::parse(MicrosoftAccount::GRAPH)?,
			Audience::Account,
			MicrosoftReader,
		)?;
		Self {
			api: mount.paced(api, Pace {
				at_once: 1,
				per_minute: 300,
				..Pace::UNLIMITED
			})?,
		}
		.xok()
	}

	/// The path under the signed in person, each of `segments` encoded as one.
	#[cfg(any(feature = "outlook", feature = "outlook_calendar"))]
	pub fn me<'a>(segments: impl IntoIterator<Item = &'a str>) -> Url {
		segments.into_iter().fold(Url::coerce("me"), Url::push)
	}

	/// Ask for the url a page or a cursor names, which the client refuses
	/// where it is not one of Graph's.
	pub fn follow(link: &str) -> Result<Request> {
		Request::get(Url::parse_absolute(link)?).xok()
	}

	/// Ask for `size` items on each page of a delta query, `$top` being for
	/// other lists.
	#[cfg(any(feature = "outlook", feature = "outlook_calendar"))]
	pub fn with_page_size(request: Request, size: usize) -> Request {
		Self::preferring(request, &format!("odata.maxpagesize={size}"))
	}

	/// Have a [`mailbox`](Self::mailbox) answer by `preference` too.
	#[cfg(any(feature = "outlook", feature = "outlook_calendar"))]
	pub fn preferring(request: Request, preference: &str) -> Request {
		request.with_header_raw(
			"Prefer",
			&format!("{}, {preference}", Self::IMMUTABLE),
		)
	}

	/// `text` as a string of an OData expression.
	#[cfg(any(
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	pub fn quoted(text: &str) -> String {
		format!("'{}'", text.replace('\'', "''"))
	}

	/// What `request` reads.
	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.ask(action, request).await?.json::<T>()
	}

	/// What `request` changes to the same end however often it is sent, ie
	/// another title for one event.
	///
	/// [`read`](Self::read) would have one that was made, and whose answer does
	/// not read, said to have failed.
	#[cfg(any(
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	pub async fn change<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		/// Longer than any request is sent again for.
		const REPEATABLE: Duration = Duration::from_secs(60 * 60);
		let resend = Resend::Keyed {
			until: Timestamp::now() + REPEATABLE,
		};
		self.api.send(action, request, resend).await?.json::<T>()
	}

	/// What `request` reads or changes to the same end, its answer no json.
	pub async fn ask(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<ApiResponse> {
		self.api.send(action, request, Resend::Safe).await
	}

	/// What `request` reads, `None` where it is not found.
	#[cfg(any(
		feature = "excel",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	pub async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		Self::found(self.read(action, request).await)
	}

	/// What `answer` found, `None` where Graph has no such thing.
	pub fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Ok(found) => Some(found).xok(),
			Err(err)
				if err.downcast_ref::<ApiError>().is_some_and(|err| {
					err.failure.kind == ApiFailureKind::NotFound
				}) =>
			{
				None.xok()
			}
			Err(err) => Err(err),
		}
	}

	/// Every item of `request`, over all its pages.
	#[cfg(any(
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	pub async fn all<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Vec<T>> {
		let mut items = Vec::new();
		let mut request = request;
		loop {
			let page = self.read::<GraphPage<T>>(action, request).await?;
			items.extend(page.value);
			match page.next {
				Some(next) => request = Self::follow(&next)?,
				None => return items.xok(),
			}
		}
	}

	/// Do what would happen twice were it sent again, `look` saying where it
	/// shows. An act Graph answers with nothing reads as `()`.
	#[cfg(any(
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	pub async fn act<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		look: &'static str,
	) -> Result<T> {
		self.api
			.send(action, request, Resend::Once { look })
			.await?
			.json::<T>()
	}

	/// What a vendor's refusal was, `None` for an error of another kind.
	#[cfg(any(feature = "excel", feature = "onedrive"))]
	pub fn refusal(err: &BevyError) -> Option<&ApiFailure> {
		err.downcast_ref::<ApiError>().map(|err| &err.failure)
	}

	#[cfg(any(feature = "excel", feature = "onedrive"))]
	pub fn is(err: &BevyError, kind: ApiFailureKind) -> bool {
		Self::refusal(err).is_some_and(|failure| failure.kind == kind)
	}

	/// Before a write whose answer was lost is asked for again.
	#[cfg(any(feature = "excel", feature = "onedrive"))]
	pub async fn pause() {
		let wait = time_ext::sleep_millis(500);
		// a js timer is polled only on the thread that made it
		#[cfg(target_arch = "wasm32")]
		let wait = beet::exports::SendWrapper::new(wait);
		wait.await;
	}

	/// A failure found here rather than answered.
	#[cfg(any(
		feature = "excel",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	pub fn failure(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: self.api.product().into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn an_id_stays_in_its_place() {
		GraphApi::me(["messages", "AAMk/1=?x", "move"])
			.to_string()
			.as_str()
			.xpect_eq("me/messages/AAMk%2F1=%3Fx/move");
		GraphApi::quoted("o'neil").as_str().xpect_eq("'o''neil'");
	}

	/// A page's url comes back as it was given, its token opaque.
	#[beet::test]
	fn follows_a_link() {
		let link = "https://graph.microsoft.com/v1.0/me/mailFolders('AQMk')/messages/delta?$skiptoken=GwcB%2BoTm";
		let request = GraphApi::follow(link).unwrap();
		request
			.get_param("$skiptoken")
			.unwrap()
			.xpect_eq("GwcB+oTm");
		request
			.url()
			.path_string()
			.as_str()
			.xpect_eq("/v1.0/me/mailFolders('AQMk')/messages/delta");
		GraphApi::follow("me/messages").map(drop).unwrap_err();
	}
}
