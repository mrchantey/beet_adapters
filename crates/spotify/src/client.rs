//! [`SpotifyClient`], the requests more than one part of the adapter makes.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// One user of Spotify, who the verbs of [`Spotify`] act as.
#[derive(Clone, Component)]
pub struct SpotifyClient {
	pub(crate) api: ApiClient,
	pub(crate) account: VendorAccount,
}

impl ProductProvider for SpotifyClient {
	fn id(&self) -> &'static str { Spotify::ID }
	fn describe(&self) -> String { format!("spotify {}", self.account.name()) }
}

impl SpotifyClient {
	/// How a write that lands on the same thing is sent again. It is no read,
	/// so an answer that will not read leaves its outcome unknown.
	pub(crate) fn repeatable() -> Resend {
		Resend::Keyed {
			until: Timestamp::now() + Duration::from_secs(60),
		}
	}

	/// What `request` answers.
	pub(crate) async fn send<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
		resend: Resend,
	) -> Result<T> {
		self.api.send(action, request, resend).await?.json::<T>()
	}

	/// What `request` answers of one thing, `None` where there is none.
	pub(crate) async fn find<T: DeserializeOwned>(
		&self,
		action: &'static str,
		request: Request,
	) -> Result<Option<T>> {
		match self.send::<T>(action, request, Resend::Safe).await {
			Ok(found) => found.xsome().xok(),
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

	/// The request for a page of the listing at `path`, the first with
	/// `params`.
	///
	/// Spotify links each page to the next, to be used
	/// "[as returned](https://developer.spotify.com/personal/documentation/web-api/concepts/api-calls)".
	/// A cursor is that link's query alone, so one given is of no other
	/// listing.
	pub(crate) fn listing(
		path: impl Into<Url>,
		params: &[(&str, &str)],
		page: Option<&PageCursor>,
	) -> Result<Request> {
		let mut request = Request::get(path);
		match page {
			Some(page) => {
				let url = Url::parse(&format!(
					"{}?{}",
					SpotifyAccount::BASE,
					page.as_str()
				))?;
				request
					.url_mut()
					.params_mut()
					.extend(url.params().iter().cloned());
			}
			None => {
				for (name, value) in params {
					request = request.with_param(name, value);
				}
			}
		}
		request.xok()
	}

	/// A page of `T`, those that are `null` left out and each with its place in
	/// the listing.
	pub(crate) fn page<T>(
		&self,
		action: &'static str,
		page: WirePage<T>,
	) -> Result<Paged<(usize, T)>> {
		let next = match &page.next {
			Some(next) => match next.split_once('?') {
				Some((_, query)) => Some(PageCursor::new(query)),
				None => {
					return Err(self.error(
						action,
						ApiFailureKind::Invalid,
						"its next page is at no address that names one",
					));
				}
			},
			None => None,
		};
		Paged {
			items: page
				.items
				.into_iter()
				.enumerate()
				.filter_map(|(index, item)| {
					(page.offset + index, item?).xsome()
				})
				.collect(),
			next,
		}
		.xok()
	}

	/// The error of a call that cannot be made, or was not answered as it
	/// should be.
	pub(crate) fn error(
		&self,
		action: &'static str,
		kind: ApiFailureKind,
		message: impl Into<String>,
	) -> BevyError {
		ApiError {
			product: Spotify::ID.into(),
			action: action.into(),
			failure: ApiFailure::new(kind, message),
		}
		.into()
	}

	/// `texts` as uris of `kinds`, `most` of them at the most.
	pub(crate) fn uris(
		texts: &[SmolStr],
		kinds: &[SpotifyKind],
		most: usize,
	) -> Result<Vec<SpotifyUri>> {
		if texts.is_empty() {
			bevybail!(
				"name an item, by its uri or the address it is shared by"
			);
		}
		if texts.len() > most {
			bevybail!(
				"Spotify takes {most} items at once, and not {}",
				texts.len()
			);
		}
		texts
			.iter()
			.map(|text| {
				let uri = SpotifyUri::parse(text)?;
				uri.among(kinds)?;
				uri.xok()
			})
			.collect()
	}
}
