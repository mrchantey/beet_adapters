//! [`ChangeArrival`], what a change's request carries.
use crate::prelude::*;
use beet::prelude::*;

/// Stamped on the request a change becomes, an extension, so it is never sent
/// and a visitor's request cannot carry one.
///
/// Not Beet's [`Arrival`](beet::prelude::Arrival), which is when a server
/// accepted a request. This says the request is a change at a vendor.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeArrival {
	/// The feed's key, as the `feed` param has it.
	pub feed: SmolStr,
	/// The product's tag, where a handler finds its handle.
	pub tag: Entity,
	pub change: Change,
}

impl ChangeArrival {
	pub fn of(request: &Request) -> Option<&Self> {
		request.extensions.get::<Self>()
	}

	/// The arrival, or an error naming `route` as only for changes.
	pub fn expect<'a>(request: &'a Request, route: &str) -> Result<&'a Self> {
		Self::of(request).ok_or_else(|| {
			HttpError::new(
				StatusCode::BAD_REQUEST,
				format!(
					"`{route}` is only for changes at a vendor, which a \
					 `ChangeServer` or `changes/poll` sends it"
				),
			)
			.into()
		})
	}

	/// `POST changes/<resource>` with the params `event`, `item` and `feed`,
	/// the change's body its own, stamped with this.
	pub fn into_request(self) -> Result<Request> {
		let mut request =
			Request::post(format!("/changes/{}", self.change.resource))
				.with_param("event", self.change.event.name())
				.with_param("feed", &self.feed);
		if let Some(item) = self.change.event.item() {
			request = request.with_param("item", item);
		}
		if let Some(body) = &self.change.body {
			request = request.with_json_body(body)?;
		}
		request.extensions.insert(self);
		request.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	#[beet::test]
	fn a_change_is_a_request() {
		let arrival = ChangeArrival {
			feed: "gmail/office/mail/inbox".into(),
			tag: Entity::PLACEHOLDER,
			change: Change::changed("mail", "m1", 3),
		};
		let request = arrival.clone().into_request().unwrap();
		request.method().xpect_eq(HttpMethod::Post);
		request.path_string().xpect_contains("changes/mail");
		request.get_param("event").xpect_eq(Some("changed"));
		request.get_param("item").xpect_eq(Some("m1"));
		ChangeArrival::expect(&request, "changes/mail")
			.unwrap()
			.xpect_eq(arrival);
		ChangeArrival::expect(&Request::post("/changes/mail"), "changes/mail")
			.unwrap_err()
			.to_string()
			.xpect_contains("changes/mail");
	}
}
