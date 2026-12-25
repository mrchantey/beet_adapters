#![doc = include_str!("../README.md")]
// the harness main for `cargo test --lib`; cfg gated so a plain build does not
// need the facade's `testing` feature
#[cfg(test)]
beet::test_main!();

#[cfg(feature = "airbnb")]
pub use beet_adapters_airbnb as airbnb;
#[cfg(feature = "airtable")]
pub use beet_adapters_airtable as airtable;
#[cfg(feature = "asana")]
pub use beet_adapters_asana as asana;
#[cfg(feature = "booking_com")]
pub use beet_adapters_booking_com as booking_com;
#[cfg(feature = "caldav")]
pub use beet_adapters_caldav as caldav;
#[cfg(feature = "calendly")]
pub use beet_adapters_calendly as calendly;
#[cfg(feature = "campaign_monitor")]
pub use beet_adapters_campaign_monitor as campaign_monitor;
#[cfg(feature = "cliniko")]
pub use beet_adapters_cliniko as cliniko;
#[cfg(feature = "cloudbeds")]
pub use beet_adapters_cloudbeds as cloudbeds;
pub use beet_adapters_core as core;
#[cfg(feature = "deputy")]
pub use beet_adapters_deputy as deputy;
#[cfg(feature = "discord")]
pub use beet_adapters_discord as discord;
#[cfg(feature = "dropbox")]
pub use beet_adapters_dropbox as dropbox;
#[cfg(feature = "employment_hero")]
pub use beet_adapters_employment_hero as employment_hero;
#[cfg(feature = "eventbrite")]
pub use beet_adapters_eventbrite as eventbrite;
#[cfg(feature = "feeds")]
pub use beet_adapters_feeds as feeds;
#[cfg(feature = "github")]
pub use beet_adapters_github as github;
#[cfg(any(
	feature = "gmail",
	feature = "google_calendar",
	feature = "google_chat",
	feature = "google_contacts",
	feature = "google_docs",
	feature = "google_drive",
	feature = "google_forms",
	feature = "google_groups",
	feature = "google_meet",
	feature = "google_photos",
	feature = "google_sheets",
	feature = "google_slides",
	feature = "google_tasks",
	feature = "google_translate",
	feature = "youtube"
))]
pub use beet_adapters_google as google;
#[cfg(feature = "home_assistant")]
pub use beet_adapters_home_assistant as home_assistant;
#[cfg(feature = "hubspot")]
pub use beet_adapters_hubspot as hubspot;
#[cfg(feature = "humanitix")]
pub use beet_adapters_humanitix as humanitix;
#[cfg(feature = "imap")]
pub use beet_adapters_imap as imap;
#[cfg(feature = "jira")]
pub use beet_adapters_jira as jira;
#[cfg(feature = "jotform")]
pub use beet_adapters_jotform as jotform;
#[cfg(feature = "klaviyo")]
pub use beet_adapters_klaviyo as klaviyo;
#[cfg(feature = "line")]
pub use beet_adapters_line as line;
#[cfg(feature = "linkedin")]
pub use beet_adapters_linkedin as linkedin;
#[cfg(feature = "mailchimp")]
pub use beet_adapters_mailchimp as mailchimp;
#[cfg(feature = "mastodon")]
pub use beet_adapters_mastodon as mastodon;
#[cfg(feature = "matrix")]
pub use beet_adapters_matrix as matrix;
#[cfg(any(
	feature = "facebook_pages",
	feature = "instagram",
	feature = "messenger",
	feature = "whatsapp"
))]
pub use beet_adapters_meta as meta;
#[cfg(any(
	feature = "excel",
	feature = "microsoft_teams",
	feature = "onedrive",
	feature = "outlook",
	feature = "outlook_calendar"
))]
pub use beet_adapters_microsoft as microsoft;
#[cfg(feature = "mindbody")]
pub use beet_adapters_mindbody as mindbody;
#[cfg(feature = "momence")]
pub use beet_adapters_momence as momence;
#[cfg(feature = "monday")]
pub use beet_adapters_monday as monday;
#[cfg(feature = "myob")]
pub use beet_adapters_myob as myob;
#[cfg(feature = "notion")]
pub use beet_adapters_notion as notion;
#[cfg(feature = "paypal")]
pub use beet_adapters_paypal as paypal;
#[cfg(feature = "peertube")]
pub use beet_adapters_peertube as peertube;
#[cfg(feature = "pinterest")]
pub use beet_adapters_pinterest as pinterest;
#[cfg(feature = "quickbooks")]
pub use beet_adapters_quickbooks as quickbooks;
#[cfg(feature = "raisely")]
pub use beet_adapters_raisely as raisely;
#[cfg(feature = "salesforce")]
pub use beet_adapters_salesforce as salesforce;
#[cfg(feature = "shopify")]
pub use beet_adapters_shopify as shopify;
#[cfg(feature = "slack")]
pub use beet_adapters_slack as slack;
#[cfg(feature = "smartthings")]
pub use beet_adapters_smartthings as smartthings;
#[cfg(feature = "spotify")]
pub use beet_adapters_spotify as spotify;
#[cfg(feature = "square")]
pub use beet_adapters_square as square;
#[cfg(feature = "squarespace")]
pub use beet_adapters_squarespace as squarespace;
#[cfg(feature = "stack_exchange")]
pub use beet_adapters_stack_exchange as stack_exchange;
#[cfg(feature = "steam")]
pub use beet_adapters_steam as steam;
#[cfg(feature = "stripe")]
pub use beet_adapters_stripe as stripe;
#[cfg(feature = "surveymonkey")]
pub use beet_adapters_surveymonkey as surveymonkey;
#[cfg(feature = "telegram")]
pub use beet_adapters_telegram as telegram;
#[cfg(feature = "ticket_tailor")]
pub use beet_adapters_ticket_tailor as ticket_tailor;
#[cfg(feature = "tiktok")]
pub use beet_adapters_tiktok as tiktok;
#[cfg(feature = "transport_nsw")]
pub use beet_adapters_transport_nsw as transport_nsw;
#[cfg(feature = "trello")]
pub use beet_adapters_trello as trello;
#[cfg(feature = "twilio")]
pub use beet_adapters_twilio as twilio;
#[cfg(feature = "twitch")]
pub use beet_adapters_twitch as twitch;
#[cfg(feature = "typeform")]
pub use beet_adapters_typeform as typeform;
#[cfg(feature = "webflow")]
pub use beet_adapters_webflow as webflow;
#[cfg(feature = "wix")]
pub use beet_adapters_wix as wix;
#[cfg(feature = "woocommerce")]
pub use beet_adapters_woocommerce as woocommerce;
#[cfg(feature = "wordpress")]
pub use beet_adapters_wordpress as wordpress;
#[cfg(feature = "x")]
pub use beet_adapters_x as x;
#[cfg(feature = "xero")]
pub use beet_adapters_xero as xero;
#[cfg(feature = "zoom")]
pub use beet_adapters_zoom as zoom;

mod plugin;

/// Exports the most commonly used items.
pub mod prelude {
	#[cfg(feature = "airbnb")]
	pub use crate::airbnb::prelude::*;
	#[cfg(feature = "airtable")]
	pub use crate::airtable::prelude::*;
	#[cfg(feature = "asana")]
	pub use crate::asana::prelude::*;
	#[cfg(feature = "booking_com")]
	pub use crate::booking_com::prelude::*;
	#[cfg(feature = "caldav")]
	pub use crate::caldav::prelude::*;
	#[cfg(feature = "calendly")]
	pub use crate::calendly::prelude::*;
	#[cfg(feature = "campaign_monitor")]
	pub use crate::campaign_monitor::prelude::*;
	#[cfg(feature = "cliniko")]
	pub use crate::cliniko::prelude::*;
	#[cfg(feature = "cloudbeds")]
	pub use crate::cloudbeds::prelude::*;
	pub use crate::core::prelude::*;
	#[cfg(feature = "deputy")]
	pub use crate::deputy::prelude::*;
	#[cfg(feature = "discord")]
	pub use crate::discord::prelude::*;
	#[cfg(feature = "dropbox")]
	pub use crate::dropbox::prelude::*;
	#[cfg(feature = "employment_hero")]
	pub use crate::employment_hero::prelude::*;
	#[cfg(feature = "eventbrite")]
	pub use crate::eventbrite::prelude::*;
	#[cfg(feature = "feeds")]
	pub use crate::feeds::prelude::*;
	#[cfg(feature = "github")]
	pub use crate::github::prelude::*;
	#[cfg(any(
		feature = "gmail",
		feature = "google_calendar",
		feature = "google_chat",
		feature = "google_contacts",
		feature = "google_docs",
		feature = "google_drive",
		feature = "google_forms",
		feature = "google_groups",
		feature = "google_meet",
		feature = "google_photos",
		feature = "google_sheets",
		feature = "google_slides",
		feature = "google_tasks",
		feature = "google_translate",
		feature = "youtube"
	))]
	pub use crate::google::prelude::*;
	#[cfg(feature = "home_assistant")]
	pub use crate::home_assistant::prelude::*;
	#[cfg(feature = "hubspot")]
	pub use crate::hubspot::prelude::*;
	#[cfg(feature = "humanitix")]
	pub use crate::humanitix::prelude::*;
	#[cfg(feature = "imap")]
	pub use crate::imap::prelude::*;
	#[cfg(feature = "jira")]
	pub use crate::jira::prelude::*;
	#[cfg(feature = "jotform")]
	pub use crate::jotform::prelude::*;
	#[cfg(feature = "klaviyo")]
	pub use crate::klaviyo::prelude::*;
	#[cfg(feature = "line")]
	pub use crate::line::prelude::*;
	#[cfg(feature = "linkedin")]
	pub use crate::linkedin::prelude::*;
	#[cfg(feature = "mailchimp")]
	pub use crate::mailchimp::prelude::*;
	#[cfg(feature = "mastodon")]
	pub use crate::mastodon::prelude::*;
	#[cfg(feature = "matrix")]
	pub use crate::matrix::prelude::*;
	#[cfg(any(
		feature = "facebook_pages",
		feature = "instagram",
		feature = "messenger",
		feature = "whatsapp"
	))]
	pub use crate::meta::prelude::*;
	#[cfg(any(
		feature = "excel",
		feature = "microsoft_teams",
		feature = "onedrive",
		feature = "outlook",
		feature = "outlook_calendar"
	))]
	pub use crate::microsoft::prelude::*;
	#[cfg(feature = "mindbody")]
	pub use crate::mindbody::prelude::*;
	#[cfg(feature = "momence")]
	pub use crate::momence::prelude::*;
	#[cfg(feature = "monday")]
	pub use crate::monday::prelude::*;
	#[cfg(feature = "myob")]
	pub use crate::myob::prelude::*;
	#[cfg(feature = "notion")]
	pub use crate::notion::prelude::*;
	#[cfg(feature = "paypal")]
	pub use crate::paypal::prelude::*;
	#[cfg(feature = "peertube")]
	pub use crate::peertube::prelude::*;
	#[cfg(feature = "pinterest")]
	pub use crate::pinterest::prelude::*;
	pub use crate::plugin::*;
	#[cfg(feature = "quickbooks")]
	pub use crate::quickbooks::prelude::*;
	#[cfg(feature = "raisely")]
	pub use crate::raisely::prelude::*;
	#[cfg(feature = "salesforce")]
	pub use crate::salesforce::prelude::*;
	#[cfg(feature = "shopify")]
	pub use crate::shopify::prelude::*;
	#[cfg(feature = "slack")]
	pub use crate::slack::prelude::*;
	#[cfg(feature = "smartthings")]
	pub use crate::smartthings::prelude::*;
	#[cfg(feature = "spotify")]
	pub use crate::spotify::prelude::*;
	#[cfg(feature = "square")]
	pub use crate::square::prelude::*;
	#[cfg(feature = "squarespace")]
	pub use crate::squarespace::prelude::*;
	#[cfg(feature = "stack_exchange")]
	pub use crate::stack_exchange::prelude::*;
	#[cfg(feature = "steam")]
	pub use crate::steam::prelude::*;
	#[cfg(feature = "stripe")]
	pub use crate::stripe::prelude::*;
	#[cfg(feature = "surveymonkey")]
	pub use crate::surveymonkey::prelude::*;
	#[cfg(feature = "telegram")]
	pub use crate::telegram::prelude::*;
	#[cfg(feature = "ticket_tailor")]
	pub use crate::ticket_tailor::prelude::*;
	#[cfg(feature = "tiktok")]
	pub use crate::tiktok::prelude::*;
	#[cfg(feature = "transport_nsw")]
	pub use crate::transport_nsw::prelude::*;
	#[cfg(feature = "trello")]
	pub use crate::trello::prelude::*;
	#[cfg(feature = "twilio")]
	pub use crate::twilio::prelude::*;
	#[cfg(feature = "twitch")]
	pub use crate::twitch::prelude::*;
	#[cfg(feature = "typeform")]
	pub use crate::typeform::prelude::*;
	#[cfg(feature = "webflow")]
	pub use crate::webflow::prelude::*;
	#[cfg(feature = "wix")]
	pub use crate::wix::prelude::*;
	#[cfg(feature = "woocommerce")]
	pub use crate::woocommerce::prelude::*;
	#[cfg(feature = "wordpress")]
	pub use crate::wordpress::prelude::*;
	#[cfg(feature = "x")]
	pub use crate::x::prelude::*;
	#[cfg(feature = "xero")]
	pub use crate::xero::prelude::*;
	#[cfg(feature = "zoom")]
	pub use crate::zoom::prelude::*;
}
