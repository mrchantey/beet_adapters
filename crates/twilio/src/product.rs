//! [`Twilio`], the product's tag.
use crate::link::*;
use crate::posts::*;
use crate::prelude::*;
use crate::reader::*;
use crate::threads::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The conversations of a Twilio account, as [`VendorThreads`]: what people text
/// to its numbers, write to its WhatsApp senders and say in its own chat.
///
/// ```bsx
/// <Twilio account=$entity:shop number="+15017122661" watch=["posts"] {PostArrivals}/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<Twilio>)]
pub struct Twilio {
	/// The [`TwilioAccount`] it works as.
	#[entities]
	pub account: Entity,
	/// The number of the account's that a thread is opened from, ie
	/// `+15017122661`. An answer goes from the one that was written to.
	#[reflect(default)]
	pub number: Option<SmolStr>,
	/// Who it posts as, `system` where nothing says. Somebody texted never sees
	/// it.
	#[reflect(default)]
	pub author: Option<SmolStr>,
	/// The conversation service it works in, ie `IS..`, the account's default
	/// where nothing says.
	#[reflect(default)]
	pub service: Option<SmolStr>,
	/// The verbs to mount, ie `vendor-threads/send`, or `vendor-threads` for
	/// each of its reads.
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// The resources to watch, `posts` being the one there is.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
}

impl Twilio {
	/// Whether `sid` is one of Twilio's [ids](https://www.twilio.com/docs/glossary/what-is-a-sid),
	/// two letters saying of what and 32 more.
	pub(crate) fn is_sid(prefix: &str, sid: &str) -> bool {
		sid.strip_prefix(prefix).is_some_and(|rest| {
			rest.len() == 32
				&& rest.chars().all(|char| char.is_ascii_alphanumeric())
		})
	}
}

impl ProductTag for Twilio {
	const ID: &'static str = "twilio";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	/// A key has what its maker allowed it, and says so to nobody.
	fn scopes() -> Vec<ScopeNeed> { Vec::new() }

	fn land(&self, mount: &mut ProductMount) -> Result {
		if let Some(service) = &self.service
			&& !Self::is_sid("IS", service)
		{
			bevybail!("`{service}` is no conversation service, ie `IS..`");
		}
		if let Some(number) = &self.number
			&& !TwilioLink::is_number(number)
		{
			bevybail!(
				"`{number}` is no number as Twilio writes one, ie \
				 `+15017122661`"
			);
		}
		let client = TwilioClient::new(mount.api(
			TwilioClient::base()?,
			Audience::Account,
			TwilioReader,
		)?);
		let media = mount.api(
			TwilioThreads::media_base()?,
			Audience::Account,
			TwilioReader,
		)?;
		let link =
			TwilioLink::new(client.clone(), mount.account()?.name(), self);
		let files = LinkedFiles::signed(mount)?;
		mount.own(client);
		mount.feed(TwilioPosts(link.clone()));
		mount.contract(VendorThreads::new(TwilioThreads { link, media, files }))
	}
}
