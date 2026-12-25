//! What X is sent and answers, of what is read.
use beet::prelude::*;
use beet_adapters_core::prelude::*;

/// What every call answers under.
#[derive(Deserialize)]
pub(crate) struct Answered<T> {
	pub data: T,
}

/// The account signed in, by
/// [Get my User](https://docs.x.com/x-api/users/get-my-user).
#[derive(Deserialize)]
pub(crate) struct User {
	pub id: SmolStr,
	pub username: SmolStr,
}

/// A post to be made, by
/// [Create Post](https://docs.x.com/x-api/posts/create-post).
#[derive(Serialize)]
pub(crate) struct NewPost {
	#[serde(skip_serializing_if = "String::is_empty")]
	pub text: String,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub media: Option<NewPostMedia>,
}

#[derive(Serialize)]
pub(crate) struct NewPostMedia {
	pub media_ids: Vec<SmolStr>,
	/// Shown on the card of a video.
	#[serde(skip_serializing_if = "Option::is_none")]
	pub title: Option<SmolStr>,
}

/// A post by its id alone.
#[derive(Deserialize)]
pub(crate) struct PublicPost {
	pub id: SmolStr,
}

impl PublicPost {
	/// Where a post is, whoever wrote it, as the examples of the reference
	/// have it.
	pub fn url(id: &str) -> Result<Url> {
		Url::parse("https://x.com/i/web/status")?.push(id).xok()
	}

	pub fn receipt(&self) -> Result<SocialReceipt> {
		SocialReceipt {
			id: SocialPostId::parse(&self.id)?,
			state: self.state()?,
		}
		.xok()
	}

	/// X has a post only once it is out.
	pub fn state(&self) -> Result<SocialPostState> {
		SocialPostState::Published {
			url: Some(Self::url(&self.id)?),
		}
		.xok()
	}
}

#[derive(Deserialize)]
pub(crate) struct Removed {
	pub deleted: bool,
}

/// A file to be uploaded in segments, by
/// [Initialize Media Upload](https://docs.x.com/x-api/media/initialize-media-upload).
#[derive(Serialize)]
pub(crate) struct NewUpload {
	pub media_type: &'static str,
	pub media_category: &'static str,
	pub total_bytes: u64,
}

/// A file no post holds yet.
#[derive(Deserialize)]
pub(crate) struct Upload {
	pub id: SmolStr,
	/// Absent from one that is ready.
	#[serde(default)]
	pub processing_info: Option<Processing>,
}

#[derive(Deserialize)]
pub(crate) struct Processing {
	pub state: SmolStr,
	#[serde(default)]
	pub check_after_secs: Option<u64>,
}

/// The text of a file, by
/// [Create Media Metadata](https://docs.x.com/x-api/media/create-media-metadata).
#[derive(Serialize)]
pub(crate) struct NewMetadata<'a> {
	pub id: &'a str,
	pub metadata: Metadata<'a>,
}

#[derive(Serialize)]
pub(crate) struct Metadata<'a> {
	pub alt_text: AltText<'a>,
}

#[derive(Serialize)]
pub(crate) struct AltText<'a> {
	pub text: &'a str,
}

/// A page of posts, by
/// [Get Posts](https://docs.x.com/x-api/users/get-posts).
#[derive(Deserialize)]
pub(crate) struct PostPage {
	/// Absent from a page with none.
	#[serde(default)]
	pub data: Vec<XPost>,
	pub meta: PageMeta,
}

#[derive(Deserialize)]
pub(crate) struct PageMeta {
	#[serde(default)]
	pub next_token: Option<SmolStr>,
}

/// A post with the fields a listing asks for.
#[derive(Deserialize)]
pub(crate) struct XPost {
	id: SmolStr,
	created_at: String,
	#[serde(flatten)]
	short: PostText,
	/// The whole of one over 280 characters. `openapi.json` calls it
	/// `note_post`, and the guides `note_tweet`.
	#[serde(default, alias = "note_tweet")]
	note_post: Option<PostText>,
}

#[derive(Deserialize)]
struct PostText {
	text: String,
	#[serde(default)]
	entities: Option<Entities>,
}

#[derive(Deserialize)]
struct Entities {
	#[serde(default)]
	urls: Option<Vec<LinkEntity>>,
}

/// A link of a text, which holds X's own short address for it.
#[derive(Deserialize)]
struct LinkEntity {
	url: Option<String>,
	expanded_url: Option<String>,
	/// Of one that is a file the post holds.
	media_key: Option<String>,
}

impl PostText {
	/// The text as its author wrote it: each link its own address, and none for
	/// a file. `&`, `<` and `>` are escaped, as the examples of the reference
	/// have the first.
	fn read(self) -> String {
		let mut text = self
			.text
			.replace("&lt;", "<")
			.replace("&gt;", ">")
			.replace("&amp;", "&");
		let links = self.entities.and_then(|entities| entities.urls);
		for link in links.unwrap_or_default() {
			let Some(short) = &link.url else { continue };
			let address = match (&link.media_key, &link.expanded_url) {
				(Some(_), _) => "",
				(None, Some(address)) => address,
				(None, None) => continue,
			};
			text = text.replacen(short.as_str(), address, 1);
		}
		text.trim().to_string()
	}
}

impl XPost {
	pub fn entry(self) -> Result<SocialPostEntry> {
		SocialPostEntry {
			published_at: Timestamp::parse_rfc3339(&self.created_at)
				.ok_or_else(|| bevyhow!("`{}` is no time", self.created_at))?,
			url: Some(PublicPost::url(&self.id)?),
			id: SocialPostId::parse(&self.id)?,
			text: self.note_post.unwrap_or(self.short).read(),
		}
		.xok()
	}
}

#[cfg(test)]
mod test {
	use super::*;
	use serde_json::json;

	fn text(more: serde_json::Value) -> String {
		let mut post = json!({
			"id": "1346889436626259968",
			"created_at": "2027-03-01T09:00:00.000Z",
			"text": "Short",
			"edit_history_post_ids": ["1346889436626259968"],
		});
		for (name, value) in more.as_object().unwrap() {
			post[name] = value.clone();
		}
		let entry = serde_json::from_value::<XPost>(post)
			.unwrap()
			.entry()
			.unwrap();
		entry
			.published_at
			.xpect_eq(Timestamp::from_secs(1_803_891_600));
		entry.url.unwrap().to_string().xpect_eq(
			"https://x.com/i/web/status/1346889436626259968".to_string(),
		);
		entry.text
	}

	/// Links are whole again, those of files gone and what was escaped is not.
	#[beet::test]
	fn reads_the_words_of_a_post() {
		text(json!({"text": "Peas &amp; beans, &lt;3 &amp;lt;"}))
			.xpect_eq("Peas & beans, <3 &lt;");
		let link = |short: &str, address: &str, media_key: Option<&str>| {
			json!({
				"start": 0, "end": 23, "url": short, "expanded_url": address,
				"display_url": "a.com", "media_key": media_key,
			})
		};
		let urls = [
			link("https://t.co/One1234567", "https://a.com/?a=1&b=2", None),
			link("https://t.co/Two1234567", "https://a.com/two", None),
			link(
				"https://t.co/Pic1234567",
				"https://x.com/garden/status/1/photo/1",
				Some("3_1"),
			),
		];
		text(json!({
			"text": "See https://t.co/One1234567 and \
				https://t.co/Two1234567 https://t.co/Pic1234567",
			"entities": {"urls": urls},
		}))
		.xpect_eq("See https://a.com/?a=1&b=2 and https://a.com/two");
		text(json!({"entities": {"urls": null}})).xpect_eq("Short");
	}

	/// A long post is read whole, by either name for it.
	#[beet::test]
	fn reads_a_long_post() {
		for name in ["note_post", "note_tweet"] {
			text(json!({
				name: {
					"text": "Long https://t.co/One1234567",
					"entities": {"urls": [{
						"start": 5, "end": 28,
						"url": "https://t.co/One1234567",
						"expanded_url": "https://a.com",
					}]},
				},
			}))
			.xpect_eq("Long https://a.com");
		}
	}
}
