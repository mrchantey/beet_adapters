//! [`AtomFormat`], Atom.
use crate::date::*;
use crate::document::*;
use crate::markup::FeedNamespace::*;
use crate::markup::*;
use crate::prelude::*;
use beet::prelude::*;

/// Reads Atom, [RFC 4287](https://www.rfc-editor.org/rfc/rfc4287.txt).
pub(crate) struct AtomFormat;

impl AtomFormat {
	pub fn read(root: &FeedNode) -> FeedDocument {
		let links = FeedLinks::of(root, Own);
		let authors = Self::authors(root);
		FeedDocument {
			about: FeedAbout {
				title: Self::plain(root, "title").unwrap_or_default(),
				description: Self::plain(root, "subtitle"),
				home_url: links.page("alternate"),
				language: root.language(),
				// a logo is the wider picture, an icon a small square (4.2.5,
				// 4.2.8)
				image: ["logo", "icon"].into_iter().find_map(|name| {
					let picture = root.child(Own, name)?;
					picture.resolve(&picture.text()?)
				}),
				updated: Self::date(root, "updated"),
				moved_to: root
					.text_of(Podcast, "new-feed-url")
					.and_then(|url| root.page(&url)),
				is_finished: false,
			},
			items: root
				.each(Own, "entry")
				.map(|entry| Self::item(&entry, &authors))
				.collect(),
			unread: default(),
			older: links.older(),
			hub: links.address("hub"),
			topic: links.address("self"),
			keeps: None,
		}
	}

	/// An entry, `authors` being the feed's.
	fn item(node: &FeedNode, authors: &[String]) -> FeedItem {
		let links = FeedLinks::of(node, Own);
		// its own, else those of the feed it was copied from, else this one's
		// (4.2.1)
		let authors = [Self::authors(node)]
			.into_iter()
			.chain(node.child(Own, "source").map(|feed| Self::authors(&feed)))
			.find(|authors| !authors.is_empty())
			.unwrap_or_else(|| authors.to_vec());
		let mut item = FeedItem {
			id: default(),
			guid: node.text_of(Own, "id"),
			title: Self::plain(node, "title"),
			url: links.page("alternate"),
			external_url: links.page("related"),
			comments_url: links.page("replies"),
			summary: node.child(Own, "summary").and_then(|it| Self::text(&it)),
			content: node.child(Own, "content").and_then(|it| Self::text(&it)),
			image: None,
			authors,
			categories: node
				.each(Own, "category")
				.filter_map(|category| {
					category
						.attribute("label")
						.or_else(|| category.attribute("term"))
						.map(ToString::to_string)
				})
				.collect(),
			published: Self::date(node, "published"),
			updated: Self::date(node, "updated"),
			attachments: default(),
		};
		for link in links.each("enclosure") {
			let Some(url) =
				link.attribute("href").and_then(|url| link.resolve(url))
			else {
				continue;
			};
			item.attach(FeedAttachment {
				url,
				media_type: link.attribute("type").map(SmolStr::new),
				bytes: link
					.attribute("length")
					.and_then(|length| length.parse().ok())
					.filter(|bytes| *bytes > 0),
				seconds: None,
				title: link.attribute("title").map(ToString::to_string),
			});
		}
		// content kept elsewhere is a file of its own (4.1.3.2)
		if let Some(content) = node.child(Own, "content")
			&& let Some(url) = content
				.attribute("src")
				.and_then(|url| content.resolve(url))
		{
			item.attach(FeedAttachment {
				url,
				media_type: content.attribute("type").map(SmolStr::new),
				..default()
			});
		}
		item.read_media(node);
		item
	}

	/// A text or a content, by its `type` (3.1.1, 4.1.3.3). `None` for one
	/// that is no text, ie a picture in base64.
	fn text(node: &FeedNode) -> Option<FeedText> {
		if node.attribute("src").is_some() {
			return None;
		}
		match node.attribute("type").unwrap_or("text") {
			"xhtml" => {
				// the `div` is no part of it
				let html = node
					.children()
					.find(|child| child.local_name() == "div")
					.map_or_else(|| node.inner_html(), |div| div.inner_html());
				FeedText::Html(html.trim().into()).written()
			}
			"html" => node.text().map(FeedText::Html),
			"text" => node.text().map(FeedText::Plain),
			media_type => {
				let media_type = media_type.to_ascii_lowercase();
				let media_type =
					media_type.split(';').next().unwrap_or_default().trim();
				match media_type {
					"text/html" => node.text().map(FeedText::Html),
					"application/xhtml+xml" => {
						FeedText::Html(node.inner_html()).written()
					}
					other if other.starts_with("text/") => {
						node.text().map(FeedText::Plain)
					}
					_ => None,
				}
			}
		}
	}

	/// The words of a text, ie of a title in html.
	fn plain(node: &FeedNode, name: &str) -> Option<String> {
		node.child(Own, name)
			.and_then(|text| Self::text(&text))
			.map(|text| text.plain())
			.filter(|text| !text.is_empty())
	}

	fn date(node: &FeedNode, name: &str) -> Option<Timestamp> {
		FeedDate::rfc3339(&node.text_of(Own, name)?)
	}

	fn authors(node: &FeedNode) -> Vec<String> {
		node.each(Own, "author")
			.filter_map(|author| author.text_of(Own, "name"))
			.map(|name| FeedText::one_line(&name))
			.collect()
	}
}
