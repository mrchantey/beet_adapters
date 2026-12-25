//! [`RssFormat`], RSS 2.0 and the versions it grew from.
use crate::date::*;
use crate::document::*;
use crate::markup::FeedNamespace::*;
use crate::markup::*;
use crate::prelude::*;
use beet::prelude::*;

/// Reads [RSS 2.0](https://www.rssboard.org/rss-specification) as the
/// [RSS profile](https://www.rssboard.org/rss-profile) advises.
pub(crate) struct RssFormat;

impl RssFormat {
	/// # Errors
	/// Errors where there is no channel.
	pub fn read(root: &FeedNode) -> Result<FeedDocument> {
		let channel = root
			.child(Own, "channel")
			.ok_or_else(|| bevyhow!("it is an RSS feed with no channel"))?;
		// what is said of the file itself, relative to the file
		let links = FeedLinks::of(&channel, Atom);
		// and all else to the channel's page where the file's address is not
		// known, as the profile suggests (4.1.1.20.4)
		let home_url = channel
			.text_of(Own, "link")
			.and_then(|link| channel.page(&link));
		let channel = channel
			.with_base(home_url.as_ref().and_then(|url| Url::parse(url).ok()));
		FeedDocument {
			about: FeedAbout {
				title: channel
					.text_of(Own, "title")
					.map(|title| FeedText::one_line(&title))
					.unwrap_or_default(),
				description: channel
					.text_of(Own, "description")
					// all but an item's description is plain (profile, 3.1)
					.map(|text| FeedText::Plain(text).plain())
					.filter(|text| !text.is_empty()),
				home_url,
				language: channel
					.text_of(Own, "language")
					.map(SmolStr::from)
					.or_else(|| channel.language()),
				image: channel.child(Own, "image").and_then(|image| {
					image.resolve(&image.text_of(Own, "url")?)
				}),
				updated: ["lastBuildDate", "pubDate"].into_iter().find_map(
					|name| FeedDate::rss(&channel.text_of(Own, name)?),
				),
				moved_to: channel
					.text_of(Podcast, "new-feed-url")
					.and_then(|url| channel.page(&url)),
				is_finished: false,
			},
			items: channel
				.each(Own, "item")
				// before 2.0 some stood beside the channel
				.chain(root.each(Own, "item"))
				.map(|item| Self::item(&item))
				.collect(),
			unread: default(),
			older: links.older(),
			hub: links.address("hub"),
			topic: links.address("self"),
			keeps: channel
				.text_of(Own, "ttl")
				.and_then(|minutes| minutes.parse::<u32>().ok())
				.map(|minutes| Duration::from_secs(u64::from(minutes) * 60)),
		}
		.xok()
	}

	/// An item, each of whose parts may be left out.
	fn item(node: &FeedNode) -> FeedItem {
		let page = |name: &str| {
			node.text_of(Own, name).and_then(|url| node.page(&url))
		};
		let guid = node.child(Own, "guid");
		let links = FeedLinks::of(node, Atom);
		let mut item = FeedItem {
			id: default(),
			guid: guid.as_ref().and_then(FeedNode::text),
			title: node
				.text_of(Own, "title")
				.map(|title| FeedText::one_line(&title)),
			// a guid is its page unless it says it is not
			url: page("link").or_else(|| links.page("alternate")).or_else(
				|| {
					guid.as_ref()
						.filter(|guid| {
							guid.attribute("isPermaLink") != Some("false")
						})
						.and_then(FeedNode::text)
						.filter(|guid| FeedAddresses::is_web(guid))
						.map(SmolStr::from)
				},
			),
			external_url: None,
			comments_url: page("comments"),
			summary: node.text_of(Own, "description").map(FeedText::Html),
			content: node.text_of(Content, "encoded").map(FeedText::Html),
			image: None,
			authors: Self::authors(node),
			categories: node
				.each(Own, "category")
				.filter_map(|category| category.text())
				.collect(),
			published: node
				.text_of(Own, "pubDate")
				.and_then(|date| FeedDate::rss(&date))
				.or_else(|| FeedDate::rfc3339(&node.text_of(Dublin, "date")?)),
			// RSS has no word for it, and some borrow Atom's
			updated: node
				.text_of(Atom, "updated")
				.and_then(|date| FeedDate::rfc3339(&date)),
			attachments: default(),
		};
		for enclosure in node.each(Own, "enclosure") {
			let Some(url) = enclosure
				.attribute("url")
				.and_then(|url| enclosure.resolve(url))
			else {
				continue;
			};
			item.attach(FeedAttachment {
				url,
				media_type: enclosure.attribute("type").map(SmolStr::new),
				// 0 is written for a length not known
				// (https://www.rssboard.org/rss-profile, 4.1.1.20.5)
				bytes: enclosure
					.attribute("length")
					.and_then(|length| length.parse().ok())
					.filter(|bytes| *bytes > 0),
				seconds: None,
				title: None,
			});
		}
		item.read_media(node);
		item
	}

	/// The names of `dc:creator`, else of `author`, which is an address with
	/// the name after it, ie `editor@example.com (Ada Example)`.
	fn authors(node: &FeedNode) -> Vec<String> {
		let creators = node
			.each(Dublin, "creator")
			.filter_map(|creator| creator.text())
			.collect::<Vec<_>>();
		if !creators.is_empty() {
			return creators;
		}
		node.each(Own, "author")
			.filter_map(|author| author.text())
			.map(|author| {
				author
					.split_once('(')
					.filter(|(address, _)| address.contains('@'))
					.map(|(_, name)| name.trim_end_matches(')').trim())
					.filter(|name| !name.is_empty())
					.unwrap_or(&author)
					.to_string()
			})
			.collect()
	}
}
