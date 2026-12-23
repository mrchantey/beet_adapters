//! [`WhatsApp`], the tag.
use super::hook::*;
use super::number::*;
use super::threads::*;
use crate::hook::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What people write to a business's WhatsApp number, as [`VendorThreads`],
/// one for each person and each group.
///
/// ```bsx
/// <WhatsApp account=$entity:garden phone_number_id="106540352242922"
/// 	business_account_id="102290129340398" watch=["posts"] {PostArrivals}/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<WhatsApp>)]
pub struct WhatsApp {
	/// The [`MetaAccount`](crate::prelude::MetaAccount) holding a system user's access token.
	#[entities]
	pub account: Entity,
	/// Meta's id for the number, never the number itself. The app's dashboard
	/// has it beneath *WhatsApp*, *API Setup*.
	pub phone_number_id: SmolStr,
	/// The WhatsApp Business Account the number is of, beside its id in the
	/// dashboard. `changes/register` has Meta tell the app of it.
	#[reflect(default)]
	pub business_account_id: Option<SmolStr>,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The resources to watch, `posts` being the one there is. The account
	/// must name its app, there being no way to hear of them but a webhook.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
}

impl WhatsApp {
	/// The one resource there is.
	pub(super) const POSTS: &'static str = "posts";

	/// Meta's id for something, refused where it is anything else, ie a phone
	/// number as it is dialed.
	fn check_id(name: &str, id: &str) -> Result {
		let is_id =
			!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
		match is_id {
			true => OK,
			false => bevybail!(
				"`{name}` is the digits Meta gives it in the app's dashboard, \
				 ie `106540352242922`, and not `{id}`"
			),
		}
	}
}

impl ProductTag for WhatsApp {
	const ID: &'static str = "whatsapp";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }

	/// By [Permissions](https://developers.facebook.com/documentation/business-messaging/whatsapp/permissions).
	fn scopes() -> Vec<ScopeNeed> {
		[
			"vendor-threads/file",
			"vendor-threads/send",
			"vendor-threads/mark-read",
			"watch/posts",
		]
		.into_iter()
		.map(|used_by| ScopeNeed {
			used_by,
			any_of: vec![ScopeSet::parse("whatsapp_business_messaging")],
		})
		.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		Self::check_id("phone_number_id", &self.phone_number_id)?;
		if let Some(id) = &self.business_account_id {
			Self::check_id("business_account_id", id)?;
		}
		let number = WhatsAppNumber::new(mount, &self.phone_number_id)?;
		match MetaHook::new(mount, WhatsAppHook::OBJECT, WhatsAppHook::FIELD)? {
			Some(hook) => mount.hook(WhatsAppHook {
				number: number.clone(),
				hook,
				business_account_id: self.business_account_id.clone(),
			}),
			None if self.watch.is_empty() => {}
			None => bevybail!(
				"WhatsApp's messages come by webhook alone, so the account \
				 needs its `app_id` and `app_secret` for `watch` to hear of any"
			),
		}
		mount.contract(VendorThreads::new(WhatsAppThreads(number)))
	}
}
