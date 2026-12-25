//! What a server is sent and answers, of what is read.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// The account signed in, by
/// [Verify account credentials](https://docs.joinmastodon.org/methods/accounts/#verify_credentials).
#[derive(Deserialize)]
pub(crate) struct User {
	pub id: SmolStr,
	pub username: SmolStr,
	/// Where its profile is.
	pub url: SmolStr,
}

/// A file no post holds yet, by
/// [MediaAttachment](https://docs.joinmastodon.org/entities/MediaAttachment/).
#[derive(Deserialize)]
pub(crate) struct Attachment {
	pub id: SmolStr,
}

/// A post to be made, by
/// [Post a new status](https://docs.joinmastodon.org/methods/statuses/#create).
#[derive(Serialize)]
pub(crate) struct NewStatus {
	#[serde(skip_serializing_if = "String::is_empty")]
	pub status: String,
	#[serde(skip_serializing_if = "Vec::is_empty")]
	pub media_ids: Vec<SmolStr>,
	/// Said each time, an account having a preference of its own.
	pub visibility: &'static str,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub scheduled_at: Option<String>,
}

/// What a post made is answered as.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum Made {
	Scheduled(ScheduledStatus),
	Status(MastodonStatus),
}

/// By [ScheduledStatus](https://docs.joinmastodon.org/entities/ScheduledStatus/).
#[derive(Deserialize)]
pub(crate) struct ScheduledStatus {
	id: SmolStr,
	scheduled_at: String,
}

/// By [Status](https://docs.joinmastodon.org/entities/Status/).
#[derive(Deserialize)]
pub(crate) struct MastodonStatus {
	pub id: SmolStr,
	created_at: String,
	visibility: SmolStr,
	/// HTML.
	content: String,
	/// What stands before the text until it is opened.
	#[serde(default)]
	spoiler_text: String,
	url: Option<String>,
}

impl Made {
	pub fn receipt(self) -> Result<SocialReceipt> {
		match self {
			Self::Status(status) => SocialReceipt {
				id: SocialPostId::parse(&status.id)?,
				state: status.state(),
			},
			Self::Scheduled(status) => SocialReceipt {
				id: ScheduledId(status.id.clone()).into_post_id()?,
				state: status.state()?,
			},
		}
		.xok()
	}
}

/// The id of a post that waits for its time, which is of another kind than a
/// post's and might be the same number.
pub(crate) struct ScheduledId(pub SmolStr);

impl ScheduledId {
	const PREFIX: &'static str = "scheduled:";

	/// `None` for the id of a post that is out.
	pub fn read(id: &SocialPostId) -> Option<Self> {
		id.as_str()
			.strip_prefix(Self::PREFIX)
			.map(|id| Self(id.into()))
	}

	fn into_post_id(self) -> Result<SocialPostId> {
		SocialPostId::parse(&format!("{}{}", Self::PREFIX, self.0))
	}
}

impl ScheduledStatus {
	pub fn state(&self) -> Result<SocialPostState> {
		SocialPostState::Scheduled(Self::time(&self.scheduled_at)?).xok()
	}

	fn time(text: &str) -> Result<Timestamp> {
		Timestamp::parse_rfc3339(text)
			.ok_or_else(|| bevyhow!("`{text}` is no time"))
	}
}

impl MastodonStatus {
	pub const PUBLIC: &'static str = "public";

	/// Whether anybody may read it, `unlisted` being one kept from timelines
	/// alone.
	fn is_public(&self) -> bool {
		matches!(self.visibility.as_str(), Self::PUBLIC | "unlisted")
	}

	pub fn state(&self) -> SocialPostState {
		match self.is_public() {
			true => SocialPostState::Published { url: self.url() },
			false => SocialPostState::Unknown(self.visibility.clone()),
		}
	}

	fn url(&self) -> Option<Url> {
		self.url.as_deref().and_then(|url| Url::parse(url).ok())
	}

	/// The words of its HTML, those of its warning first, without the
	/// `quote-inline` paragraph a server adds to a quote, to be hidden
	/// ([Quote posts](https://docs.joinmastodon.org/client/quotes/)).
	fn text(&self) -> Result<String> {
		let nodes =
			BsxNode::parse_document(&self.content, &BsxParseConfig::html())?
				.into_iter()
				.filter(|node| {
					Self::element(node)
						.and_then(|element| element.attribute("class"))
						.is_none_or(|class| !class.contains("quote-inline"))
				})
				.collect::<Vec<_>>();
		let is_paragraph = |node: &BsxNode| {
			Self::element(node).is_some_and(|element| element.tag == "p")
		};
		let mut paragraphs = vec![self.spoiler_text.trim().to_string()];
		for nodes in nodes
			.chunk_by(|last, next| !is_paragraph(last) && !is_paragraph(next))
		{
			let markup = PostMarkup::from_html(nodes, &|_, _| false.xok())?;
			paragraphs.push(markup.text.trim().to_string());
		}
		paragraphs.retain(|text| !text.is_empty());
		paragraphs.join("\n\n").xok()
	}

	fn element(node: &BsxNode) -> Option<&BsxElement> {
		match node {
			BsxNode::Element(element) => Some(element),
			_ => None,
		}
	}

	/// `None` for one not everybody may read.
	pub fn entry(self) -> Result<Option<SocialPostEntry>> {
		if !self.is_public() {
			return None.xok();
		}
		SocialPostEntry {
			id: SocialPostId::parse(&self.id)?,
			text: self.text()?,
			published_at: ScheduledStatus::time(&self.created_at)?,
			url: self.url(),
		}
		.xsome()
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn status(more: serde_json::Value) -> MastodonStatus {
		let mut status = json!({
			"id": "103254962155278888",
			"created_at": "2027-03-01T09:00:00.000Z",
			"visibility": "public",
			"content": "",
			"spoiler_text": "",
			"url": "https://social.example.org/@garden/103254962155278888",
		});
		for (name, value) in more.as_object().unwrap() {
			status[name] = value.clone();
		}
		serde_json::from_value(status).unwrap()
	}

	/// A link's `content` is three spans, of which one is shown, and all of
	/// them its address.
	#[beet::test]
	fn reads_the_words_of_a_post() {
		let link = "<a href=\"https://garden.example.com/open-day/2027\" \
			rel=\"nofollow noopener noreferrer\" target=\"_blank\">\
			<span class=\"invisible\">https://</span>\
			<span class=\"ellipsis\">garden.example.com/open-da</span>\
			<span class=\"invisible\">y/2027</span></a>";
		for (content, warning, expected) in [
			("<p>Peas &amp; beans</p>", "", "Peas & beans"),
			("<p>One<br />two</p><p>Three</p>", "", "One\ntwo\n\nThree"),
			(
				&*format!("<p>Come along: {link}</p>"),
				"",
				"Come along: https://garden.example.com/open-day/2027",
			),
			(
				"<p>Thanks <span class=\"h-card\"><a class=\"u-url mention\" \
				 href=\"https://social.example.org/@ann\">@<span>ann</span></a>\
				 </span></p>",
				"",
				"Thanks @ann",
			),
			(
				"<p>They ate it all</p>",
				"Slugs",
				"Slugs\n\nThey ate it all",
			),
			// not as this server writes one
			("Come <b>along</b> <p>Soon</p>", "", "Come along\n\nSoon"),
			("", "", ""),
		] {
			status(json!({"content": content, "spoiler_text": warning}))
				.text()
				.unwrap()
				.xpect_eq(expected);
		}
	}

	#[beet::test]
	fn tells_who_may_read_a_post() {
		for (visibility, is_public) in [
			("public", true),
			("unlisted", true),
			("private", false),
			("direct", false),
			// one of a later version
			("circle", false),
		] {
			let status = status(json!({"visibility": visibility, "url": null}));
			status.state().xpect_eq(match is_public {
				true => SocialPostState::Published { url: None },
				false => SocialPostState::Unknown(visibility.into()),
			});
			status.entry().unwrap().is_some().xpect_eq(is_public);
		}
	}

	/// What is scheduled is told from what is out, whatever its number.
	#[beet::test]
	fn tells_a_scheduled_post_by_its_id() {
		let scheduled_at = "2027-03-01T09:00:00.000Z";
		let made = |json: serde_json::Value| {
			serde_json::from_value::<Made>(json)
				.unwrap()
				.receipt()
				.unwrap()
		};
		let receipt = made(json!({
			"id": "3221", "scheduled_at": scheduled_at,
			"params": {"text": "Open day"}, "media_attachments": [],
		}));
		receipt.id.as_str().xpect_eq("scheduled:3221");
		receipt.state.xpect_eq(SocialPostState::Scheduled(
			Timestamp::parse_rfc3339(scheduled_at).unwrap(),
		));
		ScheduledId::read(&receipt.id)
			.unwrap()
			.0
			.as_str()
			.xpect_eq("3221");

		let receipt = made(json!({
			"id": "3221", "created_at": scheduled_at, "visibility": "public",
			"content": "", "url": null,
		}));
		receipt.id.as_str().xpect_eq("3221");
		ScheduledId::read(&receipt.id).is_none().xpect_true();
	}
}
