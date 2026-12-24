//! [`ClinikoAccount`], somebody at a practice by a key of theirs.
use crate::prelude::*;
use crate::types::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;
use std::sync::Arc;

/// Somebody at a practice on Cliniko, signed in with an
/// [API key](https://docs.api.cliniko.com/) of theirs,
/// which does whatever they may.
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = VendorAccount::on_insert::<ClinikoAccount>)]
pub struct ClinikoAccount {
	/// What a command calls it, ie `clinic`.
	pub name: SmolStr,
	/// The name of the secret holding the key.
	pub secret: SmolStr,
	/// The [shard](https://docs.api.cliniko.com/guides/urls) to ask, ie `au2`,
	/// the end of the key. A key with none is `au1`'s.
	pub shard: SmolStr,
	/// The email address Cliniko writes to about what this does, which it asks
	/// of every program and may refuse one without.
	pub contact: SmolStr,
}

impl ClinikoAccount {
	/// What every address of the API is under.
	pub(crate) fn base(&self) -> Result<Url> {
		// two letters and a number, by the guide to shards
		let (region, number) = match self.shard.is_char_boundary(2) {
			true => self.shard.split_at(2),
			false => ("", ""),
		};
		let is_shard = region.chars().all(|char| char.is_ascii_alphabetic())
			&& matches!(number.len(), 1..=2)
			&& number.chars().all(|char| char.is_ascii_digit());
		match is_shard {
			true => Url::parse(format!(
				"https://api.{}.cliniko.com/v1",
				self.shard.to_ascii_lowercase()
			)),
			false => bevybail!(
				"`{}` is no shard of Cliniko's, ie `au2`, the end of a key",
				self.shard
			),
		}
	}

	/// `api` asking for JSON and saying who is asking, as
	/// [Cliniko wants both said](https://docs.api.cliniko.com/).
	pub(crate) fn named(&self, api: ApiClient) -> Result<ApiClient> {
		let is_address =
			self.contact.split_once('@').is_some_and(|(name, host)| {
				!name.is_empty() && host.contains('.')
			}) && self
				.contact
				.chars()
				.all(|char| char.is_ascii_graphic() && !"()".contains(char));
		match is_address {
			true => api
				.with_header("accept", "application/json")
				.with_header(
					"user-agent",
					&format!("beet_adapters ({})", self.contact),
				)
				.xok(),
			false => bevybail!(
				"`contact` is to be an email address Cliniko can write to, \
				 found `{}`",
				self.contact
			),
		}
	}
}

impl VendorAccountProvider for ClinikoAccount {
	fn vendor(&self) -> &'static str { Cliniko::ID }
	fn name(&self) -> &SmolStr { &self.name }
	fn secret(&self) -> &SmolStr { &self.secret }

	fn sign_in(&self, _: &SecretStore) -> Result<VendorSignIn> {
		VendorSignIn::Key(KeyPlacement::BasicUsername).xok()
	}

	fn api(&self, auth: Arc<dyn RequestAuth>) -> Result<ApiClient> {
		ApiClient::new(Cliniko::ID, self.base()?, auth, ClinikoReader)
			.xmap(|api| self.named(api))
	}

	/// Whose key it is.
	fn identity(&self, api: ApiClient) -> Reply<VendorAccountIdentity> {
		Box::pin(async move {
			let user = api
				.send(
					"read whose key it is",
					Request::get("user"),
					Resend::Safe,
				)
				.await?
				.json::<WireUser>()?;
			VendorAccountIdentity {
				name: Some(user.name()),
				id: Some(user.id),
			}
			.xok()
		})
	}
}

#[cfg(test)]
mod test {
	use super::*;

	fn account(shard: &str, contact: &str) -> ClinikoAccount {
		ClinikoAccount {
			name: "clinic".into(),
			secret: "KEY".into(),
			shard: shard.into(),
			contact: contact.into(),
		}
	}

	/// A shard is a name, so a tag cannot send the key elsewhere.
	#[beet::test]
	fn asks_no_other_host() {
		let base = |shard| account(shard, "desk@example.com").base();
		for shard in ["au2", "UK3", "us1"] {
			base(shard).unwrap().to_string().xpect_eq(format!(
				"https://api.{}.cliniko.com/v1",
				shard.to_lowercase()
			));
		}
		for shard in ["", "au", "example.com/", "au1.example.com/", "é1"] {
			base(shard).xpect_err();
		}
	}

	#[beet::test]
	fn says_who_is_asking() {
		let named = |contact| {
			let account = account("au1", contact);
			let api = ApiClient::new(
				Cliniko::ID,
				account.base().unwrap(),
				Arc::new(NoAuth),
				ClinikoReader,
			);
			account.named(api).is_ok()
		};
		named("desk@example.com").xpect_true();
		for contact in ["", "desk", "@example.com", "a@b.c) (d"] {
			named(contact).xpect_false();
		}
	}
}
