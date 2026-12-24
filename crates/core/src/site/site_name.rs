//! [`SiteName`], what an adapter knows a thing on a page by.
use beet::prelude::*;

/// A thing on a site's page, ie its send button, and what finds it.
///
/// A site's names are kept together in one file of its adapter, since they are
/// what breaks as the site changes.
///
/// ```
/// # use beet_adapters_core::prelude::*;
/// # use beet::prelude::*;
/// let send = SiteName::new("send button", [
/// 	Locator::css("[data-testid=send]"),
/// 	Locator::role("button").named("Send"),
/// ]);
/// assert_eq!(send.to_string(), "send button");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteName {
	/// What an error calls it, ie `send button`.
	pub name: &'static str,
	/// What finds it, the steadiest first: an attribute the site keeps, then a
	/// role and its name, which change with the site's language. A role is
	/// skipped where the browser cannot look for one, as Chromium cannot in a
	/// tab behind another and a lent browser never can, so it is not the only
	/// one.
	pub locators: Vec<Locator>,
}

impl SiteName {
	/// The thing an error calls `name`, found by the first of `locators` that
	/// matches one element.
	pub fn new(
		name: &'static str,
		locators: impl IntoIterator<Item = Locator>,
	) -> Self {
		Self {
			name,
			locators: locators.into_iter().collect(),
		}
	}

	/// How long a role is waited for: Chromium answers none for a tab behind
	/// another, and says nothing of it.
	const ROLE_WAIT: Duration = Duration::from_secs(2);

	/// What `page` holds by this name now.
	///
	/// # Errors
	/// Errors where the page is in no browser that can look for it, or cannot
	/// be asked. A page moving under the call holds nothing yet.
	pub(super) async fn look(&self, page: &Page) -> Result<SiteSighting> {
		let mut has_roles = page.supports(PageAbility::RoleLocator);
		let mut is_asked = false;
		let mut sighting = SiteSighting::Nothing;
		for locator in &self.locators {
			let is_role = matches!(locator, Locator::Role { .. });
			if is_role && !has_roles {
				continue;
			}
			let locating = page.locate(locator);
			let located = match is_role {
				true => async_ext::timeout(Self::ROLE_WAIT, locating).await,
				false => locating.await.xok(),
			};
			let mut found = match located {
				Ok(Ok(found)) => found,
				Ok(Err(err)) if BrowserError::is_stale(&err) => {
					return SiteSighting::Nothing.xok();
				}
				Ok(Err(err)) => return Err(err),
				Err(_) => {
					has_roles = false;
					continue;
				}
			};
			is_asked = true;
			match (found.len(), &sighting) {
				(1, _) => return SiteSighting::One(found.remove(0)).xok(),
				(count, SiteSighting::Nothing) if count > 1 => {
					sighting = SiteSighting::Several(count);
				}
				_ => {}
			}
		}
		if !is_asked {
			// never nothing, which would pass a gate nobody looked at
			return Err(BrowserError::Unsupported {
				provider: page.describe().into(),
				ability: PageAbility::RoleLocator,
			}
			.into());
		}
		sighting.xok()
	}
}

impl core::fmt::Display for SiteName {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		f.write_str(self.name)
	}
}

/// What a page holds by a [`SiteName`] at one moment.
pub(super) enum SiteSighting {
	/// Nothing, which it may yet.
	Nothing,
	/// The one thing meant.
	One(WebElement),
	/// This many, any of which would be a guess.
	Several(usize),
}
