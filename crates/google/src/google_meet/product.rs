//! [`GoogleMeet`], the tag.
use super::client::*;
use super::verbs::*;
use crate::prelude::*;
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The meetings of a [`GoogleAccount`]: the calls held in them, who came, what
/// was said, and one made or ended.
///
/// ```bsx
/// <GoogleMeet account=$entity:office
/// 	verbs=["google_meet/conferences", "google_meet/participants"]
/// 	watch=["conferences"]/>
/// ```
#[derive(Debug, Clone, Component, Reflect)]
#[reflect(Component)]
#[component(on_insert = ProductMount::on_insert::<GoogleMeet>)]
pub struct GoogleMeet {
	#[entities]
	pub account: Entity,
	/// As [`ProductTag::verbs`].
	#[reflect(default)]
	pub verbs: Vec<SmolStr>,
	/// `conferences` for each call the account organized, once it is over.
	#[reflect(default)]
	pub watch: Vec<SmolStr>,
	/// How often to ask what ended, five minutes by default.
	#[reflect(default)]
	pub every: Option<Duration>,
}

impl GoogleMeet {
	/// Only what this client's project made.
	const CREATED: &'static str =
		"https://www.googleapis.com/auth/meetings.space.created";
	const READONLY: &'static str =
		"https://www.googleapis.com/auth/meetings.space.readonly";
	/// Half of what one person has a minute for reads
	/// (<https://developers.google.com/workspace/meet/api/guides/limits>).
	const PACE: Pace = Pace {
		at_once: 4,
		per_minute: 300,
		..Pace::UNLIMITED
	};
	/// Half of what they have for any other write, by the same page.
	const WRITE_PACE: Pace = Pace {
		at_once: 1,
		per_minute: 50,
		..Pace::UNLIMITED
	};
	/// Half of what they have for making a space, by the same page.
	const CREATE_PACE: Pace = Pace {
		at_once: 1,
		per_minute: 5,
		..Pace::UNLIMITED
	};
}

impl ProductTag for GoogleMeet {
	const ID: &'static str = "google_meet";
	fn source(&self) -> ProductSource { ProductSource::Account(self.account) }
	fn verbs(&self) -> &[SmolStr] { &self.verbs }
	fn watch(&self) -> &[SmolStr] { &self.watch }
	fn every(&self) -> Option<Duration> { self.every }

	/// By each method's page. A read takes [`CREATED`](Self::CREATED) too, and
	/// then leaves out what the project did not make without saying so, so it
	/// is not asked for one.
	fn scopes() -> Vec<ScopeNeed> {
		let reads = [
			"google_meet/space",
			"google_meet/conferences",
			"google_meet/participants",
			"google_meet/sessions",
			"google_meet/recordings",
			"google_meet/transcripts",
			"google_meet/transcript",
			"google_meet/notes",
			"watch/conferences",
		]
		.map(|used_by| (used_by, Self::READONLY));
		let acts = ["google_meet/create-space", "google_meet/end-conference"]
			.map(|used_by| (used_by, Self::CREATED));
		reads
			.into_iter()
			.chain(acts)
			.map(|(used_by, scope)| ScopeNeed {
				used_by,
				any_of: vec![[scope].into_iter().collect()],
			})
			.collect()
	}

	fn land(&self, mount: &mut ProductMount) -> Result {
		// 1. its clients
		mount.vendor::<GoogleAccount>()?;
		let api = GoogleAccount::client(mount, GoogleMeetClient::BASE)?;
		let client = GoogleMeetClient {
			api: mount.paced(api.clone(), Self::PACE)?,
			spaces: mount.paced(api.clone(), Self::CREATE_PACE)?,
			writes: mount.paced(api, Self::WRITE_PACE)?,
			account: mount.account()?.clone(),
		};
		// 2. what tells of calls
		mount.own(client.clone());
		for verb in [
			Verb::read::<GoogleMeetSpace>("google_meet/space/:space"),
			Verb::read::<GoogleMeetConferences>("google_meet/conferences"),
			Verb::read::<GoogleMeetParticipants>(
				"google_meet/participants/:conference",
			),
			Verb::read::<GoogleMeetSessions>(
				"google_meet/sessions/:conference/:participant",
			),
			Verb::read::<GoogleMeetRecordings>(
				"google_meet/recordings/:conference",
			),
			Verb::read::<GoogleMeetTranscripts>(
				"google_meet/transcripts/:conference",
			),
			Verb::read::<GoogleMeetTranscript>(
				"google_meet/transcript/:conference/:transcript",
			),
			Verb::read::<GoogleMeetNotes>("google_meet/notes/:conference"),
			// 3. and what acts, nobody being told of a new space
			Verb::write::<GoogleMeetCreateSpace>("google_meet/create-space")
				.shows(GoogleMeetCreateSpace::describe),
			Verb::shared::<GoogleMeetEndConference>(
				"google_meet/end-conference/:space",
			)
			.and(VerbLabel::Permanent)
			.shows(GoogleMeetEndConference::describe),
		] {
			mount.verb(verb);
		}
		mount.feed(client.feed());
		OK
	}
}
