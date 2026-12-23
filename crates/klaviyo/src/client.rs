//! [`KlaviyoClient`], what every contract asks of an account.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use serde_json::Value as Json;

/// The API as one account asks it, which [`Klaviyo`] lands for its own verb.
/// The contracts are reached by their handles.
#[derive(Debug, Clone, Component)]
pub struct KlaviyoClient {
	pub(crate) api: ApiClient,
	pub(crate) account: VendorAccount,
	/// The lists watched, every one where none is named.
	pub(crate) audiences: Vec<AudienceId>,
}

impl ProductProvider for KlaviyoClient {
	fn id(&self) -> &'static str { Klaviyo::ID }
	fn describe(&self) -> String { format!("klaviyo {}", self.account.name()) }
}

impl KlaviyoClient {
	/// What each body is, by [JSON:API](https://jsonapi.org).
	pub(crate) const JSON_API: &'static str = "application/vnd.api+json";

	/// The most that profiles and campaigns answer in a page.
	pub(crate) const PAGE: usize = 100;

	/// An error of Klaviyo's own kind for what was never sent.
	pub(crate) fn invalid(
		action: &str,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Klaviyo::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(ApiFailureKind::Invalid, message),
		}
		.into()
	}

	/// Whether Klaviyo refused with this kind.
	pub(crate) fn is_failure(err: &BevyError, kind: ApiFailureKind) -> bool {
		err.downcast_ref::<ApiError>()
			.is_some_and(|err| err.failure.kind == kind)
	}

	/// `None` for what is not there.
	pub(crate) fn found<T>(answer: Result<T>) -> Result<Option<T>> {
		match answer {
			Err(err) if Self::is_failure(&err, ApiFailureKind::NotFound) => {
				None.xok()
			}
			answer => answer.map(Some),
		}
	}

	/// `collection/id/..`, each segment escaped.
	pub(crate) fn path(collection: &str, segments: &[&str]) -> Result<Url> {
		segments
			.iter()
			.fold(Url::parse(collection)?, |url, segment| url.push(*segment))
			.xok()
	}

	/// `request` with `data` as its document.
	pub(crate) fn document(request: Request, data: &Json) -> Result<Request> {
		request
			.with_body(Body::from_json(&serde_json::json!({ "data": data }))?)
			.with_content_type(MediaType::from_content_type(Self::JSON_API))
			.xok()
	}

	/// `text` as a
	/// [filter](https://developers.klaviyo.com/en/docs/filtering_) writes a
	/// string.
	pub(crate) fn quoted(text: &str) -> String {
		format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
	}

	/// The filter finding whoever has this address.
	///
	/// Klaviyo compares with regard to case and does not say how it keeps an
	/// address, so one is asked for as it is given and in lower case.
	pub(crate) fn by_email<'a>(
		emails: impl IntoIterator<Item = &'a str>,
	) -> String {
		let mut asked = Vec::new();
		for email in emails {
			for email in [email.to_string(), email.to_lowercase()] {
				let email = Self::quoted(&email);
				if !asked.contains(&email) {
					asked.push(email);
				}
			}
		}
		format!("any(email,[{}])", asked.join(","))
	}

	/// The ids of the lists to watch.
	pub(crate) async fn watched(&self) -> Result<Vec<SmolStr>> {
		match self.audiences.is_empty() {
			false => self
				.audiences
				.iter()
				.map(|id| SmolStr::new(id.as_str()))
				.collect::<Vec<_>>(),
			true => WireList::all(&self.api)
				.await?
				.into_iter()
				.map(|list| list.id)
				.collect(),
		}
		.xok()
	}

	/// A page of profiles, of the whole account or of those on `list`.
	pub(crate) async fn profiles(
		&self,
		action: &'static str,
		list: Option<&str>,
		query: ProfileQuery<'_>,
	) -> Result<WirePage<WireProfile>> {
		let url = match list {
			Some(list) => Self::path("lists", &[list, "profiles"])?,
			None => Self::path("profiles", &[])?,
		};
		let request =
			Request::get(url).with_param("page[size]", &Self::PAGE.to_string());
		let request = match query.is_consent {
			true => request
				.with_param("additional-fields[profile]", "subscriptions"),
			false => request,
		};
		let request = [
			("filter", query.filter.as_deref()),
			("sort", query.sort),
			("page[cursor]", query.cursor),
		]
		.into_iter()
		.fold(request, |request, (param, value)| match value {
			Some(value) => request.with_param(param, value),
			None => request,
		});
		self.api.send(action, request, Resend::Safe).await?.json()
	}
}

/// Which profiles to ask for.
#[derive(Default)]
pub(crate) struct ProfileQuery<'a> {
	pub filter: Option<String>,
	pub sort: Option<&'static str>,
	pub cursor: Option<&'a str>,
	/// Whether to say what each agreed to.
	pub is_consent: bool,
}

#[cfg(test)]
mod test {
	use super::*;

	/// An address cannot end the filter it is in.
	#[beet::test]
	fn quotes_an_address() {
		KlaviyoClient::by_email(["Ada@example.com"])
			.xpect_eq(r#"any(email,["Ada@example.com","ada@example.com"])"#);
		KlaviyoClient::by_email([r#"a"]),any(\@example.com"#])
			.xpect_eq(r#"any(email,["a\"]),any(\\@example.com"])"#);
	}
}
