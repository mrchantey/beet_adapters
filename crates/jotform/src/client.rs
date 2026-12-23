//! [`JotformClient`], what the forms, their feed and their hook share.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

#[derive(Clone)]
pub(crate) struct JotformClient {
	pub api: ApiClient,
	pub account: VendorAccount,
	/// The one Jotform writes every time in.
	pub zone: TimeZoneId,
	/// Those watched, every one where there are none.
	pub forms: Vec<FormId>,
}

/// A page of submissions, asked for by its cursor.
///
/// A filter holds only for what meets all of it, so those edited since are
/// asked for after those created since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SubmissionPage {
	is_edited: bool,
	offset: usize,
}

impl SubmissionPage {
	const EDITED: &'static str = "edited";
	const CREATED: &'static str = "created";

	fn parse(cursor: Option<&PageCursor>) -> Result<Self> {
		let Some(cursor) = cursor.map(PageCursor::as_str) else {
			return Self {
				is_edited: false,
				offset: 0,
			}
			.xok();
		};
		match cursor.split_once(':') {
			Some((kind @ (Self::EDITED | Self::CREATED), offset)) => Self {
				is_edited: kind == Self::EDITED,
				offset: offset.parse()?,
			}
			.xok(),
			_ => bevybail!("`{cursor}` is no page of submissions"),
		}
	}

	fn cursor(self) -> PageCursor {
		let kind = match self.is_edited {
			true => Self::EDITED,
			false => Self::CREATED,
		};
		PageCursor::new(format!("{kind}:{}", self.offset))
	}
}

impl ProductProvider for JotformClient {
	fn id(&self) -> &'static str { Jotform::ID }
	fn describe(&self) -> String { format!("jotform {}", self.account.name()) }
}

impl JotformClient {
	/// The most a page may hold, a day's calls being few.
	pub const PAGE: usize = 1_000;
	/// The status of what was put in the trash.
	pub const DELETED: &'static str = "DELETED";

	/// The path of a form, or of a part of it.
	pub fn path(form: &FormId, segments: &[&str]) -> Url {
		segments
			.iter()
			.fold(Url::coerce("form").push(form.as_str()), |url, segment| {
				url.push(*segment)
			})
	}

	/// What was answered, `None` where it is not found.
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

	pub async fn read<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<T> {
		self.api.send(action, request, Resend::Safe).await?.json()
	}

	/// A page of a list, the first made first, so that one made while it is
	/// read moves none past.
	pub fn page(path: impl Into<Url>, offset: usize) -> Request {
		Request::get(path)
			.with_param("limit", &Self::PAGE.to_string())
			.with_param("offset", &offset.to_string())
			.with_param("orderby", "id")
			.with_param("direction", "ASC")
	}

	/// The instant of a time Jotform gives, ie `2023-11-30 19:13:47`, which
	/// says nothing of its zone.
	pub fn time(&self, time: &str) -> Result<Timestamp> {
		ZonedTime::from_local(&time.replacen(' ', "T", 1), self.zone.clone())?
			.at
			.xok()
	}

	/// When it was last changed, which for one never edited is when it was
	/// submitted.
	pub fn modified(&self, submission: &WireSubmission) -> Result<Timestamp> {
		let created = self.time(&submission.created_at)?;
		match submission.updated_at.is_empty() {
			true => created,
			false => self.time(&submission.updated_at)?.max(created),
		}
		.xok()
	}

	/// A page of what was submitted to `form` or edited at or after `since`,
	/// `None` for each of the forms watched.
	pub async fn submissions(
		&self,
		form: Option<&FormId>,
		since: Option<Timestamp>,
		page: Option<&PageCursor>,
	) -> Result<Paged<WireSubmission>> {
		let page = SubmissionPage::parse(page)?;
		// 1. asked for to the second, and only after it
		let mut filter = serde_json::Map::new();
		if let Some(since) = since {
			let before = Timestamp::from_secs(since.secs() - 1);
			let before = ZonedTime::new(before, self.zone.clone())
				.format_local()?
				.replacen('T', " ", 1);
			let name = match page.is_edited {
				true => "updated_at:gt",
				false => "created_at:gt",
			};
			filter.insert(name.into(), json!(before));
		}
		let path = match form {
			Some(form) => Self::path(form, &["submissions"]),
			None => Url::coerce("user/submissions"),
		};
		if form.is_none() && !self.forms.is_empty() {
			filter.insert("formIDs".into(), json!(self.forms));
		}
		let mut request = Self::page(path, page.offset);
		if !filter.is_empty() {
			let filter = Json::Object(filter).to_string();
			request = request.with_param("filter", &filter);
		}
		let found = self
			.read::<WirePage<WireSubmission>>("list submissions", request)
			.await?;
		// 2. then the next, and after the last of those created, those edited
		let next = match (found.may_follow(), page.is_edited) {
			(true, _) => Some(SubmissionPage {
				offset: page.offset + found.content.len(),
				..page
			}),
			(false, false) => since.map(|_| SubmissionPage {
				is_edited: true,
				offset: 0,
			}),
			(false, true) => None,
		};
		// 3. and kept by the time itself, each on one of the two
		let mut items = Vec::new();
		for submission in found.content {
			let is_meant = match since {
				None => true,
				Some(since) => {
					let created = self.time(&submission.created_at)?;
					match page.is_edited {
						false => created >= since,
						true => {
							created < since
								&& self.modified(&submission)? >= since
						}
					}
				}
			};
			if is_meant && submission.status != Self::DELETED {
				items.push(submission);
			}
		}
		Paged {
			items,
			next: next.map(SubmissionPage::cursor),
		}
		.xok()
	}
}
