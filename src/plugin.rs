//! The plugin registering every enabled adapter, so an entry resolves its types
//! by tag.
use beet::prelude::*;

/// The types of every adapter whose feature is enabled.
#[derive(Default)]
pub struct AdaptersPlugin;

impl Plugin for AdaptersPlugin {
	// unread where no adapter is enabled
	#[allow(unused_variables)]
	fn build(&self, app: &mut App) {
		#[cfg(feature = "airbnb")]
		app.add_plugins(crate::airbnb::prelude::AirbnbPlugin);
		#[cfg(feature = "airtable")]
		app.add_plugins(crate::airtable::prelude::AirtablePlugin);
		#[cfg(feature = "asana")]
		app.add_plugins(crate::asana::prelude::AsanaPlugin);
		#[cfg(feature = "booking_com")]
		app.add_plugins(crate::booking_com::prelude::BookingComPlugin);
		#[cfg(feature = "caldav")]
		app.add_plugins(crate::caldav::prelude::CalDavPlugin);
		#[cfg(feature = "calendly")]
		app.add_plugins(crate::calendly::prelude::CalendlyPlugin);
		#[cfg(feature = "campaign_monitor")]
		app.add_plugins(
			crate::campaign_monitor::prelude::CampaignMonitorPlugin,
		);
		#[cfg(feature = "cliniko")]
		app.add_plugins(crate::cliniko::prelude::ClinikoPlugin);
		#[cfg(feature = "cloudbeds")]
		app.add_plugins(crate::cloudbeds::prelude::CloudbedsPlugin);
		#[cfg(feature = "deputy")]
		app.add_plugins(crate::deputy::prelude::DeputyPlugin);
		#[cfg(feature = "discord")]
		app.add_plugins(crate::discord::prelude::DiscordPlugin);
		#[cfg(feature = "dropbox")]
		app.add_plugins(crate::dropbox::prelude::DropboxPlugin);
		#[cfg(feature = "employment_hero")]
		app.add_plugins(crate::employment_hero::prelude::EmploymentHeroPlugin);
		#[cfg(feature = "eventbrite")]
		app.add_plugins(crate::eventbrite::prelude::EventbritePlugin);
		#[cfg(feature = "feeds")]
		app.add_plugins(crate::feeds::prelude::FeedsPlugin);
		#[cfg(feature = "github")]
		app.add_plugins(crate::github::prelude::GithubPlugin);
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
		app.add_plugins(crate::google::prelude::GooglePlugin);
		#[cfg(feature = "home_assistant")]
		app.add_plugins(crate::home_assistant::prelude::HomeAssistantPlugin);
		#[cfg(feature = "hubspot")]
		app.add_plugins(crate::hubspot::prelude::HubSpotPlugin);
		#[cfg(feature = "humanitix")]
		app.add_plugins(crate::humanitix::prelude::HumanitixPlugin);
		#[cfg(feature = "imap")]
		app.add_plugins(crate::imap::prelude::ImapPlugin);
		#[cfg(feature = "jira")]
		app.add_plugins(crate::jira::prelude::JiraPlugin);
		#[cfg(feature = "jotform")]
		app.add_plugins(crate::jotform::prelude::JotformPlugin);
		#[cfg(feature = "klaviyo")]
		app.add_plugins(crate::klaviyo::prelude::KlaviyoPlugin);
		#[cfg(feature = "line")]
		app.add_plugins(crate::line::prelude::LinePlugin);
		#[cfg(feature = "linkedin")]
		app.add_plugins(crate::linkedin::prelude::LinkedInPlugin);
		#[cfg(feature = "mailchimp")]
		app.add_plugins(crate::mailchimp::prelude::MailchimpPlugin);
		#[cfg(feature = "mastodon")]
		app.add_plugins(crate::mastodon::prelude::MastodonPlugin);
		#[cfg(feature = "matrix")]
		app.add_plugins(crate::matrix::prelude::MatrixPlugin);
		#[cfg(any(
			feature = "facebook_pages",
			feature = "instagram",
			feature = "messenger",
			feature = "whatsapp"
		))]
		app.add_plugins(crate::meta::prelude::MetaPlugin);
		#[cfg(any(
			feature = "excel",
			feature = "microsoft_teams",
			feature = "onedrive",
			feature = "outlook",
			feature = "outlook_calendar"
		))]
		app.add_plugins(crate::microsoft::prelude::MicrosoftPlugin);
		#[cfg(feature = "mindbody")]
		app.add_plugins(crate::mindbody::prelude::MindbodyPlugin);
		#[cfg(feature = "momence")]
		app.add_plugins(crate::momence::prelude::MomencePlugin);
		#[cfg(feature = "monday")]
		app.add_plugins(crate::monday::prelude::MondayPlugin);
		#[cfg(feature = "myob")]
		app.add_plugins(crate::myob::prelude::MyobPlugin);
		#[cfg(feature = "notion")]
		app.add_plugins(crate::notion::prelude::NotionPlugin);
		#[cfg(feature = "paypal")]
		app.add_plugins(crate::paypal::prelude::PayPalPlugin);
		#[cfg(feature = "peertube")]
		app.add_plugins(crate::peertube::prelude::PeerTubePlugin);
		#[cfg(feature = "pinterest")]
		app.add_plugins(crate::pinterest::prelude::PinterestPlugin);
		#[cfg(feature = "quickbooks")]
		app.add_plugins(crate::quickbooks::prelude::QuickBooksPlugin);
		#[cfg(feature = "raisely")]
		app.add_plugins(crate::raisely::prelude::RaiselyPlugin);
		#[cfg(feature = "salesforce")]
		app.add_plugins(crate::salesforce::prelude::SalesforcePlugin);
		#[cfg(feature = "shopify")]
		app.add_plugins(crate::shopify::prelude::ShopifyPlugin);
		#[cfg(feature = "slack")]
		app.add_plugins(crate::slack::prelude::SlackPlugin);
		#[cfg(feature = "smartthings")]
		app.add_plugins(crate::smartthings::prelude::SmartThingsPlugin);
		#[cfg(feature = "spotify")]
		app.add_plugins(crate::spotify::prelude::SpotifyPlugin);
		#[cfg(feature = "square")]
		app.add_plugins(crate::square::prelude::SquarePlugin);
		#[cfg(feature = "squarespace")]
		app.add_plugins(crate::squarespace::prelude::SquarespacePlugin);
		#[cfg(feature = "stack_exchange")]
		app.add_plugins(crate::stack_exchange::prelude::StackExchangePlugin);
		#[cfg(feature = "steam")]
		app.add_plugins(crate::steam::prelude::SteamPlugin);
		#[cfg(feature = "stripe")]
		app.add_plugins(crate::stripe::prelude::StripePlugin);
		#[cfg(feature = "surveymonkey")]
		app.add_plugins(crate::surveymonkey::prelude::SurveyMonkeyPlugin);
		#[cfg(feature = "telegram")]
		app.add_plugins(crate::telegram::prelude::TelegramPlugin);
		#[cfg(feature = "ticket_tailor")]
		app.add_plugins(crate::ticket_tailor::prelude::TicketTailorPlugin);
		#[cfg(feature = "tiktok")]
		app.add_plugins(crate::tiktok::prelude::TikTokPlugin);
		#[cfg(feature = "transport_nsw")]
		app.add_plugins(crate::transport_nsw::prelude::TransportNswPlugin);
		#[cfg(feature = "trello")]
		app.add_plugins(crate::trello::prelude::TrelloPlugin);
		#[cfg(feature = "twilio")]
		app.add_plugins(crate::twilio::prelude::TwilioPlugin);
		#[cfg(feature = "twitch")]
		app.add_plugins(crate::twitch::prelude::TwitchPlugin);
		#[cfg(feature = "typeform")]
		app.add_plugins(crate::typeform::prelude::TypeformPlugin);
		#[cfg(feature = "webflow")]
		app.add_plugins(crate::webflow::prelude::WebflowPlugin);
		#[cfg(feature = "wix")]
		app.add_plugins(crate::wix::prelude::WixPlugin);
		#[cfg(feature = "woocommerce")]
		app.add_plugins(crate::woocommerce::prelude::WooCommercePlugin);
		#[cfg(feature = "wordpress")]
		app.add_plugins(crate::wordpress::prelude::WordPressPlugin);
		#[cfg(feature = "x")]
		app.add_plugins(crate::x::prelude::XPlugin);
		#[cfg(feature = "xero")]
		app.add_plugins(crate::xero::prelude::XeroPlugin);
		#[cfg(feature = "zoom")]
		app.add_plugins(crate::zoom::prelude::ZoomPlugin);
	}
}

#[cfg(all(test, feature = "cli"))]
mod test {
	use crate::prelude::*;
	use beet::prelude::*;

	/// `main.bsx` loads as an entry does, every tag and spread registered.
	#[beet::test]
	fn main_loads() {
		let mut app = App::new();
		app.add_plugins((BeetPlugins, AdaptersPlugin));
		BsxParser::spawn_checked(app.world_mut(), include_str!("../main.bsx"))
			.unwrap();
	}
}
