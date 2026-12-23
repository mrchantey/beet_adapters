//! The blog of a [`MockSite`], what it is written in and its pictures.
use super::rows::*;
use super::site::*;
use beet::exports::bytes::Bytes;
use beet::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

impl MockSite {
	/// The next of its posts, two of three being out and one of six waiting for
	/// its day.
	pub fn write(&mut self, changed: i64) {
		let index = self.drafts.len();
		let id = id(POST, index);
		self.drafts.push(json!({
			"id": id,
			"title": format!("Open day {index}"),
			"excerpt": "",
			"status": "UNPUBLISHED",
			"hasUnpublishedChanges": false,
			"createdDate": time(changed),
			"editedDate": time(changed),
			"seoSlug": format!("open-day-{index}"),
			"slugs": [format!("open-day-{index}")],
			"richContent": { "nodes": [] },
		}));
		match index % 6 {
			0..4 => self.put_out(index, changed),
			4 => merge(
				&mut self.drafts[index],
				json!({
					"status": "SCHEDULED",
					"scheduledPublishDate": time(now() + 30 * DAY),
				}),
			),
			_ => {}
		}
	}

	/// Where a post is, by a slug.
	fn address(slug: &Json) -> Json {
		json!({
			"base": "https://shop.example.com",
			"path": format!("/post/{}", slug.as_str().unwrap()),
		})
	}

	/// By [Publish Draft Post](https://dev.wix.com/docs/api-reference/business-solutions/blog/draft-posts/publish-draft-post).
	fn put_out(&mut self, index: usize, published: i64) {
		let draft = &mut self.drafts[index];
		merge(
			draft,
			json!({
				"status": "PUBLISHED",
				"hasUnpublishedChanges": false,
				"scheduledPublishDate": null,
			}),
		);
		let post = json!({
			"id": draft["id"],
			"title": draft["title"],
			"excerpt": draft["excerpt"],
			"slug": draft["seoSlug"],
			"firstPublishedDate": time(published),
			"lastPublishedDate": time(published),
			"hasUnpublishedChanges": false,
			"media": draft["media"],
			"url": Self::address(&draft["seoSlug"]),
		});
		self.posts.retain(|held| held["id"] != post["id"]);
		self.posts.push(post);
	}

	/// A draft as it is asked for, where it will be being said only on request.
	fn shown(draft: &Json, has_url: bool) -> Json {
		let mut draft = draft.clone();
		if has_url {
			draft["url"] = Self::address(&draft["seoSlug"]);
		}
		draft
	}

	/// Write the fields of `body` that a draft has, by the limits of
	/// [Create Draft Post](https://dev.wix.com/docs/api-reference/business-solutions/blog/draft-posts/create-draft-post).
	fn keep_draft(&mut self, index: usize, body: &Json) -> Result<(), Refused> {
		let fields = body["draftPost"].as_object().ok_or(INVALID)?;
		let is_over = |name: &str, most: usize| {
			fields
				.get(name)
				.and_then(Json::as_str)
				.is_some_and(|text| text.chars().count() > most)
		};
		if is_over("title", 200) || is_over("excerpt", 500) {
			return Err(INVALID);
		}
		let mut change = json!({});
		for (name, value) in fields {
			match name.as_str() {
				"title" | "excerpt" | "richContent" | "memberId" => {
					change[name] = value.clone();
				}
				"media" => {
					let is_shown = value["displayed"] == true;
					let image = &value["wixMedia"]["image"];
					if is_shown && !image["id"].is_string() {
						return Err(INVALID);
					}
					change[name] = value.clone();
				}
				"seoSlug" => {
					// one that is another's is numbered
					let slug = value.as_str().ok_or(INVALID)?;
					let own = &self.drafts[index]["id"];
					let is_taken = self
						.posts
						.iter()
						.any(|post| post["slug"] == slug && post["id"] != *own);
					change[name] = match is_taken {
						true => format!("{slug}-1"),
						false => slug.to_lowercase(),
					}
					.into();
				}
				_ => return Err(INVALID),
			}
		}
		change["editedDate"] = time(now()).into();
		change["hasUnpublishedChanges"] =
			(self.drafts[index]["status"] == "PUBLISHED").into();
		merge(&mut self.drafts[index], change);
		Ok(())
	}

	/// By [Update Draft Post](https://dev.wix.com/docs/api-reference/business-solutions/blog/draft-posts/update-draft-post).
	fn act_on_draft(&mut self, index: usize, body: &Json) -> SiteAnswer {
		self.keep_draft(index, body)?;
		let draft = &mut self.drafts[index];
		match body["action"].as_str().unwrap_or("UPDATE") {
			"UPDATE" => {}
			"UPDATE_PUBLISH" => self.put_out(index, now()),
			"UPDATE_SCHEDULE" => {
				let date = &body["scheduledPublishDate"];
				if !date.is_string() || millis(date) <= now() {
					return Err(INVALID);
				}
				merge(
					draft,
					json!({
						"status": "SCHEDULED", "scheduledPublishDate": date,
					}),
				);
			}
			"UPDATE_REVERT_TO_DRAFT" | "UPDATE_CANCEL_SCHEDULE" => {
				merge(
					draft,
					json!({
						"status": "UNPUBLISHED",
						"scheduledPublishDate": null,
						"hasUnpublishedChanges": false,
					}),
				);
				let id = draft["id"].clone();
				self.posts.retain(|post| post["id"] != id);
			}
			_ => return Err(INVALID),
		}
		Ok(json!({ "draftPost": self.drafts[index] }))
	}

	pub fn blog(
		&mut self,
		method: &str,
		path: &[&str],
		params: &RequestParams,
		body: &Json,
	) -> SiteAnswer {
		const DRAFTS: Queried = Queried {
			name: "draftPosts",
			paging: "pagingMetadata",
			tells_next: false,
			filters: &["id", "editedDate", "scheduledPublishDate", "title"],
			sorts: &["id", "editedDate", "scheduledPublishDate", "title"],
		};
		const POSTS: Queried = Queried {
			name: "posts",
			paging: "pagingMetadata",
			tells_next: false,
			filters: &["id", "slug", "title", "lastPublishedDate"],
			sorts: &["id", "slug", "title", "lastPublishedDate"],
		};
		let has_url = params.get("fieldsets") == Some("URL")
			|| body["fieldsets"] == json!(["URL"]);
		let place = |site: &Self, id: &str| {
			site.drafts
				.iter()
				.position(|draft| draft["id"] == id)
				.ok_or(MISSING)
		};
		match (method, path) {
			("POST", ["posts", "query"]) => POSTS.page(
				&mut self.cursors,
				self.is_circling,
				&body["query"],
				&self.posts,
			),
			("GET", ["posts", id]) => {
				Ok(json!({ "post": by_id(&self.posts, id)? }))
			}
			("POST", ["draft-posts", "query"]) => {
				let rows = self
					.drafts
					.iter()
					.filter(|draft| draft["status"] != "DELETED")
					.map(|draft| Self::shown(draft, has_url))
					.collect::<Vec<_>>();
				DRAFTS.page(
					&mut self.cursors,
					self.is_circling,
					&body["query"],
					&rows,
				)
			}
			("GET", ["draft-posts", id]) => {
				let draft = by_id(&self.drafts, id)?;
				Ok(json!({ "draftPost": Self::shown(draft, has_url) }))
			}
			("POST", ["draft-posts"]) => {
				let index = self.drafts.len();
				self.drafts.push(json!({
					"id": id(POST, index),
					"title": "",
					"excerpt": "",
					"status": "UNPUBLISHED",
					"hasUnpublishedChanges": false,
					"createdDate": time(now()),
				}));
				if let Err(refused) = self.keep_draft(index, body) {
					self.drafts.pop();
					return Err(refused);
				}
				if body["publish"] == true {
					self.put_out(index, now());
				}
				let draft = Self::shown(&self.drafts[index], has_url);
				Ok(json!({ "draftPost": draft }))
			}
			("PATCH", ["draft-posts", id]) => {
				self.act_on_draft(place(self, id)?, body)
			}
			("POST", ["draft-posts", id, "publish"]) => {
				let index = place(self, id)?;
				if self.drafts[index]["title"] == "" {
					return Err((
						400,
						"POST_TITLE_REQUIRED",
						"A post needs a title.",
					));
				}
				self.put_out(index, now());
				Ok(json!({ "postId": id }))
			}
			// By https://dev.wix.com/docs/api-reference/business-solutions/blog/draft-posts/delete-draft-post
			// only what was changed since goes of one that is out
			("DELETE", ["draft-posts", id]) => {
				let index = place(self, id)?;
				let draft = &mut self.drafts[index];
				match draft["status"].as_str() {
					Some("DELETED") => return Err(MISSING),
					Some("PUBLISHED")
						if draft["hasUnpublishedChanges"] == false =>
					{
						return Err(MISSING);
					}
					Some("PUBLISHED") => {
						draft["hasUnpublishedChanges"] = false.into();
					}
					_ => draft["status"] = "DELETED".into(),
				}
				Ok(json!({}))
			}
			_ => Err(MISSING),
		}
	}

	/// By [Convert To Ricos Document](https://dev.wix.com/docs/api-reference/assets/rich-content/ricos-documents/convert-to-ricos-document),
	/// each paragraph a node of its text.
	pub fn convert(body: &Json) -> SiteAnswer {
		let html = body["html"].as_str().ok_or(INVALID)?;
		if html.is_empty() || html.chars().count() > 30_000 {
			return Err(INVALID);
		}
		let (mut text, mut is_tag) = (String::new(), false);
		for char in html.chars() {
			match char {
				'<' => is_tag = true,
				'>' => is_tag = false,
				char if !is_tag => text.push(char),
				_ => {}
			}
		}
		Ok(json!({ "document": { "nodes": [{
			"type": "PARAGRAPH", "id": "p1",
			"nodes": [{ "type": "TEXT", "id": "", "nodes": [],
				"textData": { "text": text, "decorations": [] } }],
		}] } }))
	}

	/// By [Upload API](https://dev.wix.com/docs/api-reference/assets/media/media-manager/files/upload-api).
	pub fn keep_file(&mut self, media_type: &str, bytes: &Bytes) -> SiteAnswer {
		if !media_type.starts_with("image/") || bytes.is_empty() {
			return Err((
				400,
				"MISMATCH_MIME_TYPE",
				"The file is not of its type.",
			));
		}
		self.made += 1;
		let id = format!("2acbb8_{:032}~mv2.png", self.made);
		Ok(json!({ "file": {
			"id": id,
			"displayName": "image.png",
			"url": format!("https://static.wixstatic.com/media/{id}"),
			"parentFolderId": "media-root",
			"private": false,
			"mediaType": "IMAGE",
			"operationStatus": "PENDING",
		} }))
	}
}
