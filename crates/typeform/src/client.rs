//! [`TypeformClient`], what the forms, their feed and their hook share.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

#[derive(Clone)]
pub(crate) struct TypeformClient {
	pub api: ApiClient,
	pub account: VendorAccount,
	/// The one of [`TypeformAccount::HOSTS`] it asks.
	pub host: SmolStr,
	/// Those watched.
	pub forms: Vec<FormId>,
}

impl ProductProvider for TypeformClient {
	fn id(&self) -> &'static str { Typeform::ID }
	fn describe(&self) -> String { format!("typeform {}", self.account.name()) }
}

impl TypeformClient {
	/// How many responses to ask for, of the thousand there may be.
	pub const PAGE: usize = 250;

	/// The path of a form, or of a part of it.
	pub fn path(form: &FormId, segments: &[&str]) -> Url {
		segments
			.iter()
			.fold(Url::coerce("forms").push(form.as_str()), |url, segment| {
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

	/// A form by its id.
	///
	/// ## Errors
	/// Errors where the account keeps its responses at another address, since
	/// this one would answer that there are none.
	pub async fn form(&self, form: &FormId) -> Result<WireForm> {
		const ACTION: &str = "get form";
		let request = Request::get(Self::path(form, &[]));
		let found = self
			.api
			.send(ACTION, request, Resend::Safe)
			.await?
			.json::<WireForm>()?;
		let elsewhere = found.links.responses.as_deref().and_then(|link| {
			let link = link.strip_prefix("https://")?;
			TypeformAccount::HOSTS
				.into_iter()
				.filter(|host| *host != self.host)
				.find(|host| {
					link.strip_prefix(host)
						.is_some_and(|rest| rest.starts_with('/'))
				})
		});
		match elsewhere {
			None => found.xok(),
			Some(host) => Err(ApiError {
				product: Typeform::ID.into(),
				action: ACTION.into(),
				failure: ApiFailure::new(
					ApiFailureKind::Invalid,
					format!(
						"its responses are kept at `{host}`, so name that as \
						 the account's `host`"
					),
				),
			}
			.into()),
		}
	}

	/// A page of the finished responses of `form` submitted at or after
	/// `since`, the last first, and where to go on.
	///
	/// The first page asks for the form too, since no answer is documented for
	/// the responses of one that is gone or is kept elsewhere.
	pub async fn responses(
		&self,
		form: &FormId,
		since: Option<Timestamp>,
		before: Option<&str>,
	) -> Result<Paged<WireResponse>> {
		// 1. asked for to the second
		if before.is_none() {
			self.form(form).await?;
		}
		let mut request = Request::get(Self::path(form, &["responses"]))
			.with_param("page_size", &Self::PAGE.to_string())
			.with_param("response_type", "completed");
		if let Some(since) = since {
			request =
				request.with_param("since", &since.secs().max(0).to_string());
		}
		if let Some(before) = before {
			request = request.with_param("before", before);
		}
		let found = self
			.api
			.send("list responses", request, Resend::Safe)
			.await?
			.json::<WireResponses>()?;
		// 2. more, where the page is full or says so
		let is_more = found.items.len() >= Self::PAGE || found.page_count > 1;
		let next = found
			.items
			.last()
			.filter(|_| is_more)
			.map(|last| PageCursor::new(last.token.clone()));
		// 3. and kept by the time itself
		let mut items = Vec::new();
		let mut is_past = !found.items.is_empty();
		for response in found.items {
			let is_since = match since {
				Some(since) => response.submitted()? >= since,
				None => true,
			};
			if is_since {
				is_past = false;
				items.push(response);
			}
		}
		Paged {
			items,
			// a page with none that recent has none after it
			next: next.filter(|_| !is_past),
		}
		.xok()
	}
}
