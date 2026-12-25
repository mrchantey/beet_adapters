//! [`FeedDocument`], a feed's file as it was read, whichever format it is in.
use crate::atom::*;
use crate::json_feed::*;
use crate::markup::*;
use crate::prelude::*;
use crate::rss::*;
use beet::prelude::*;

/// One file of a feed: its newest items, or some of its older.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct FeedDocument {
	pub about: FeedAbout,
	/// In the publisher's order, each once.
	pub items: Vec<FeedItem>,
	/// What stood among the items and is none.
	pub unread: Vec<UnreadItem>,
	/// The address of the next older file, as it was written there.
	pub older: Option<SmolStr>,
	/// The hub that tells of its changes, and what the feed is called there.
	pub hub: Option<SmolStr>,
	pub topic: Option<SmolStr>,
	/// How long the publisher suggests it is kept before it is asked for again.
	pub keeps: Option<Duration>,
}

/// An item that could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnreadItem {
	/// A digest of what was there.
	pub key: SmolStr,
	pub error: String,
}

impl FeedDocument {
	/// Read `body`, a file of the feed the scene calls `name`.
	///
	/// `base` resolves its relative addresses, and is left out for one at a
	/// secret address, which they would hold part of.
	///
	/// # Errors
	/// Errors where it is no feed, quoting nothing of it.
	pub fn read(
		name: &str,
		body: &[u8],
		content_type: Option<&str>,
		base: Option<Url>,
	) -> Result<Self> {
		let text = FeedBytes::decode(body, content_type)?;
		let text = text.trim_start_matches(|ch: char| {
			ch.is_whitespace() || ch == '\u{feff}'
		});
		// told by what it is, publishers sending any media type
		let mut document = match text.chars().next() {
			Some('{') => JsonFeedFormat::read(text, base)?,
			Some('<') => Self::read_markup(text, base)?,
			Some(_) => bevybail!("it is no feed, but some other text"),
			None => bevybail!("it is empty"),
		};
		document.name_items(name);
		document.xok()
	}

	fn read_markup(text: &str, base: Option<Url>) -> Result<Self> {
		// a page is not xml, and is what an address given by mistake answers
		if FeedNode::is_web_page(text) {
			bevybail!(
				"it is a web page and no feed: give the address the page \
				 links as its feed"
			);
		}
		let root = FeedNode::parse(text)?;
		let root = FeedNode::root(&root, base);
		match root.local_name() {
			"rss" => RssFormat::read(&root),
			"feed" if root.root_uri() == FeedNamespace::ATOM => {
				AtomFormat::read(&root).xok()
			}
			"feed" => bevybail!("it is an Atom feed from before Atom 1.0"),
			"RDF" => bevybail!("it is an RSS 1.0 feed, and only 2.0 is read"),
			_ => bevybail!("it is xml of some other kind, and no feed"),
		}
	}

	/// Give each item its id, and one told of twice once, the latest changed
	/// of them where the first stood
	/// ([RFC 4287, 4.1.1](https://www.rfc-editor.org/rfc/rfc4287.txt)).
	fn name_items(&mut self, name: &str) {
		// a link more than one item has, and no id, tells none of them apart
		let mut links = HashMap::<SmolStr, usize>::default();
		for item in self.items.iter().filter(|item| item.guid.is_none()) {
			if let Some(url) = &item.url {
				*links.entry(url.clone()).or_default() += 1;
			}
		}
		let mut places = HashMap::<SmolStr, usize>::default();
		let mut items = Vec::<FeedItem>::with_capacity(self.items.len());
		for mut item in core::mem::take(&mut self.items) {
			let is_shared = item.guid.is_none()
				&& item.url.as_ref().is_some_and(|url| {
					links.get(url).is_some_and(|count| *count > 1)
				});
			let known_by = match is_shared {
				true => item.known_among(),
				false => item.known_by(),
			};
			let key = digest_ext::stable_id(known_by.as_bytes());
			item.id = format!("{name}:{key}").into();
			match places.get(&key) {
				Some(place) => {
					if item.updated > items[*place].updated {
						items[*place] = item;
					}
				}
				None => {
					places.insert(key, items.len());
					items.push(item);
				}
			}
		}
		self.items = items;
	}
}

impl FeedItem {
	/// What tells it from any other of its feed: the publisher's id, else its
	/// page, else what it says.
	fn known_by(&self) -> String {
		match (&self.guid, &self.url) {
			(Some(guid), _) => guid.clone(),
			(None, Some(url)) => url.to_string(),
			(None, None) => {
				let text = self.summary.as_ref().or(self.content.as_ref());
				format!(
					"{}\n{}",
					self.title.as_deref().unwrap_or_default(),
					text.map(FeedText::plain).unwrap_or_default()
				)
			}
		}
	}

	/// What tells it from the others that share its link: that link, its title
	/// and its files.
	fn known_among(&self) -> String {
		let mut parts = vec![
			self.url.as_deref().unwrap_or_default(),
			self.title.as_deref().unwrap_or_default(),
		];
		parts.extend(self.attachments.iter().map(|file| file.url.as_str()));
		parts.join("\n")
	}

	/// Tells this from what it was before a change: when its publisher says it
	/// last changed, else a digest of what it says.
	pub(crate) fn version(&self) -> SmolStr {
		if let Some(updated) = self.updated {
			return updated.millis().to_string().into();
		}
		let text = |text: &Option<FeedText>| match text {
			Some(FeedText::Plain(text) | FeedText::Html(text)) => text.clone(),
			None => default(),
		};
		let mut parts = vec![
			self.title.clone().unwrap_or_default(),
			self.url.as_deref().unwrap_or_default().to_string(),
			text(&self.summary),
			text(&self.content),
		];
		parts.extend(self.attachments.iter().map(|file| file.url.to_string()));
		digest_ext::stable_id(parts.join("\u{0}").as_bytes())
	}

	/// The most files kept of one item, each new one being compared with all
	/// before it.
	const MOST_FILES: usize = 100;

	/// Add a file, unless it is there already, ie by Media RSS and as an
	/// enclosure, what one leaves out taken from the other.
	pub(crate) fn attach(&mut self, file: FeedAttachment) {
		let is_full = self.attachments.len() >= Self::MOST_FILES;
		match self
			.attachments
			.iter_mut()
			.find(|held| held.url == file.url)
		{
			Some(held) => {
				held.media_type = held.media_type.take().or(file.media_type);
				held.bytes = held.bytes.or(file.bytes);
				held.seconds = held.seconds.or(file.seconds);
				held.title = held.title.take().or(file.title);
			}
			None if is_full => {}
			None => self.attachments.push(file),
		}
	}

	/// Read what Media RSS says of an item, its group and its content, what is
	/// said nearer the file standing before what is said further out
	/// ([Media RSS, 4 and 5](https://www.rssboard.org/media-rss)).
	pub(crate) fn read_media(&mut self, item: &FeedNode) {
		const MEDIA: FeedNamespace = FeedNamespace::Media;
		let groups = item.each(MEDIA, "group").collect::<Vec<_>>();
		let mut contents = item.each(MEDIA, "content").collect::<Vec<_>>();
		for group in &groups {
			// each content beside the group it is in
			contents.extend(group.each(MEDIA, "content"));
		}
		// read once, however many files there are
		let item_title = Self::media_text(item, "title");
		for (holder, group) in core::iter::once((item, None))
			.chain(groups.iter().map(|group| (group, Some(group))))
		{
			let outer_title = group
				.and_then(|group| Self::media_text(group, "title"))
				.or_else(|| item_title.clone());
			for content in holder.each(MEDIA, "content") {
				let Some(url) = content
					.attribute("url")
					.and_then(|url| content.resolve(url))
				else {
					continue;
				};
				let title = Self::media_text(&content, "title")
					.or_else(|| outer_title.clone());
				self.attach(FeedAttachment {
					url,
					media_type: content.attribute("type").map(SmolStr::new),
					bytes: content
						.attribute("fileSize")
						.and_then(|bytes| bytes.parse().ok())
						.filter(|bytes| *bytes > 0),
					seconds: content
						.attribute("duration")
						.and_then(|seconds| seconds.parse::<f64>().ok())
						.filter(|seconds| *seconds > 0.0)
						.map(|seconds| seconds as u64),
					title: title.map(|title| title.plain()),
				});
			}
		}
		// strongest first
		let places =
			|| contents.iter().chain(&groups).chain(core::iter::once(item));
		// the pictures come in order of importance (5.6)
		self.image = self.image.take().or_else(|| {
			places().find_map(|media| {
				let picture = media.child(MEDIA, "thumbnail")?;
				picture.resolve(picture.attribute("url")?)
			})
		});
		// what a video's page says of it, there being no text beside it
		if self.summary.is_none() && self.content.is_none() {
			self.summary = places()
				.find_map(|media| Self::media_text(media, "description"));
		}
	}

	/// A text of Media RSS, plain unless its `type` says `html` (5.3, 5.4).
	fn media_text(node: &FeedNode, name: &str) -> Option<FeedText> {
		let child = node.child(FeedNamespace::Media, name)?;
		let is_html = child.attribute("type") == Some("html");
		child.text().map(match is_html {
			true => FeedText::Html,
			false => FeedText::Plain,
		})
	}
}

/// The `link` elements of Atom, which RSS borrows for the same ends.
pub(crate) struct FeedLinks<'a>(Vec<FeedNode<'a>>);

impl<'a> FeedLinks<'a> {
	/// The links of `parent`.
	pub fn of(parent: &FeedNode<'a>, namespace: FeedNamespace) -> Self {
		Self(parent.each(namespace, "link").collect())
	}

	/// Those of `rel`, which is `alternate` where it is left out
	/// ([RFC 4287, 4.2.7.2](https://www.rfc-editor.org/rfc/rfc4287.txt)).
	pub fn each<'b>(
		&'b self,
		rel: &'b str,
	) -> impl Iterator<Item = &'b FeedNode<'a>> {
		/// Where a registered relation's name may be written whole.
		const REGISTERED: &str = "http://www.iana.org/assignments/relation/";
		self.0.iter().filter(move |link| {
			let said = link.attribute("rel").unwrap_or("alternate");
			said.strip_prefix(REGISTERED).unwrap_or(said) == rel
		})
	}

	/// The first address of `rel`, whole.
	pub fn address(&self, rel: &str) -> Option<SmolStr> {
		self.each(rel)
			.find_map(|link| link.resolve(link.attribute("href")?))
	}

	/// The first of `rel` as it is written, within any `xml:base`.
	pub fn written(&self, rel: &str) -> Option<SmolStr> {
		self.each(rel).find_map(|link| {
			let address = link.attribute("href")?;
			link.resolve(address).or_else(|| Some(address.into()))
		})
	}

	/// The page of `rel`, one of html before any other.
	pub fn page(&self, rel: &str) -> Option<SmolStr> {
		let is_html = |link: &&FeedNode| {
			link.attribute("type")
				.is_none_or(|media_type| media_type.starts_with("text/html"))
		};
		self.each(rel)
			.find(is_html)
			.or_else(|| self.each(rel).next())
			.and_then(|link| link.page(link.attribute("href")?))
	}

	/// Where the feed goes on into its past
	/// ([RFC 5005, 3 and 4](https://www.rfc-editor.org/rfc/rfc5005.txt)).
	pub fn older(&self) -> Option<SmolStr> {
		self.written("next")
			.or_else(|| self.written("prev-archive"))
	}
}

#[cfg(test)]
mod test {
	use super::*;

	const BASE: &str = "https://www.example.com/feeds/all";

	fn read(text: &str) -> Result<FeedDocument> {
		FeedDocument::read(
			"news",
			text.as_bytes(),
			None,
			Url::parse(BASE)?.xsome(),
		)
	}

	fn instant(text: &str) -> Option<Timestamp> {
		Timestamp::parse_rfc3339(text).unwrap().xsome()
	}

	/// Every element that is read, as the RSS profile's examples write them.
	#[beet::test]
	fn reads_rss() {
		let document = read(
			r#"<?xml version="1.0" encoding="utf-8"?>
<?xml-stylesheet href="style.xsl"?>
<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"
	xmlns:dc="http://purl.org/dc/elements/1.1/"
	xmlns:media="http://search.yahoo.com/mrss/"
	xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"
	xmlns:atom="http://www.w3.org/2005/Atom">
<channel>
	<itunes:title>Not the title</itunes:title>
	<atom:link href="https://www.example.com/feeds/all" rel="self"/>
	<title>Example &amp; Co</title>
	<link>https://www.example.com/</link>
	<description><![CDATA[Words <b>and</b> music]]></description>
	<language>en-au</language>
	<lastBuildDate>Sun, 1 Mar 2026 10:00:00 +1100</lastBuildDate>
	<image><url>/logo.png</url><title>x</title></image>
	<ttl>60</ttl>
	<itunes:new-feed-url>https://feeds.example.com/new</itunes:new-feed-url>
	<item>
		<title>One &lt;b&gt;
			two</title>
		<itunes:title>Not this</itunes:title>
		<link>/one</link>
		<guid isPermaLink="false">tag:1</guid>
		<description>&lt;p&gt;Short&lt;/p&gt;</description>
		<content:encoded><![CDATA[<p>Long</p>]]></content:encoded>
		<dc:creator>Ada Example</dc:creator>
		<author>ada@example.com (Someone Else)</author>
		<category domain="x">Music</category>
		<category>Words</category>
		<comments>https://www.example.com/one#comments</comments>
		<pubDate>Sat, 28 Feb 2026 09:30:00 EST</pubDate>
		<enclosure url="/one.mp3" length="0" type="audio/mpeg"/>
		<media:group>
			<media:content url="https://www.example.com/one.mp3" fileSize="1234" duration="61.5"/>
			<media:content url="/one.ogg" type="audio/ogg"/>
			<media:thumbnail url="/one.jpg"/>
		</media:group>
	</item>
	<item>
		<guid>https://www.example.com/two</guid>
		<description>Only this</description>
		<author>bo@example.com (Bo Example)</author>
		<pubDate>some day</pubDate>
	</item>
</channel></rss>"#,
		)
		.unwrap();
		document.about.xpect_eq(FeedAbout {
			title: "Example & Co".into(),
			description: Some("Words <b>and</b> music".into()),
			home_url: Some("https://www.example.com/".into()),
			language: Some("en-au".into()),
			image: Some("https://www.example.com/logo.png".into()),
			updated: instant("2026-02-28T23:00:00Z"),
			moved_to: Some("https://feeds.example.com/new".into()),
			is_finished: false,
		});
		document.keeps.xpect_eq(Some(Duration::from_secs(3_600)));
		document.topic.as_deref().xpect_eq(Some(BASE));
		let [one, two] = document.items.as_slice() else {
			panic!("two items");
		};
		one.clone().xpect_eq(FeedItem {
			id: one.id.clone(),
			guid: Some("tag:1".into()),
			title: Some("One <b> two".into()),
			url: Some("https://www.example.com/one".into()),
			external_url: None,
			comments_url: Some("https://www.example.com/one#comments".into()),
			summary: Some(FeedText::Html("<p>Short</p>".into())),
			content: Some(FeedText::Html("<p>Long</p>".into())),
			image: Some("https://www.example.com/one.jpg".into()),
			authors: vec!["Ada Example".into()],
			categories: vec!["Music".into(), "Words".into()],
			published: instant("2026-02-28T14:30:00Z"),
			updated: None,
			attachments: vec![
				FeedAttachment {
					url: "https://www.example.com/one.mp3".into(),
					media_type: Some("audio/mpeg".into()),
					bytes: Some(1234),
					seconds: Some(61),
					title: None,
				},
				FeedAttachment {
					url: "https://www.example.com/one.ogg".into(),
					media_type: Some("audio/ogg".into()),
					..default()
				},
			],
		});
		// a guid is the page unless it says it is not, and a date that will not
		// read costs the date
		two.url
			.as_deref()
			.xpect_eq(Some("https://www.example.com/two"));
		two.authors.xpect_eq(vec!["Bo Example".to_string()]);
		two.published.xpect_none();
	}

	/// The kinds of text, base and author of RFC 4287.
	#[beet::test]
	fn reads_atom() {
		let document = read(
			r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:x="http://www.w3.org/1999/xhtml"
	xml:lang="en" xml:base="https://www.example.com/blog/">
	<title type="html">Less &amp;lt; &lt;em&gt;more&lt;/em&gt;</title>
	<subtitle>Notes</subtitle>
	<link href="feed" rel="self"/><link href="."/>
	<link rel="prev-archive" href="2025"/>
	<link rel="hub" href="https://hub.example.com/"/>
	<updated>2026-03-01T00:00:00Z</updated>
	<author><name>Ada Example</name><email>ada@example.com</email></author>
	<logo>logo.png</logo>
	<entry>
		<title>One</title><id>urn:1</id>
		<updated>2026-02-01T00:00:00+11:00</updated>
		<summary>Old</summary>
	</entry>
	<entry xml:base="2026/">
		<title type="xhtml"><x:div>Two <x:b>bold</x:b></x:div></title><id>urn:2</id>
		<link href="two.json" type="application/json"/>
		<link href="two" type="text/html"/>
		<link rel="enclosure" href="two.mp3" type="audio/mpeg" length="5" title="Sound"/>
		<published>2026-02-01T00:00:00Z</published>
		<updated>2026-02-02T00:00:00Z</updated>
		<author><name>Bo Example</name></author>
		<category term="music" label="Music"/><category term="words"/>
		<content type="xhtml"><x:div><x:p>Hi<x:br/></x:p></x:div></content>
	</entry>
	<entry>
		<title>One again</title><id>urn:1</id>
		<updated>2026-02-03T00:00:00Z</updated>
		<content type="image/png" src="/one.png"/>
	</entry>
</feed>"#,
		)
		.unwrap();
		document.about.title.as_str().xpect_eq("Less < more");
		document.about.language.as_deref().xpect_eq(Some("en"));
		document
			.about
			.image
			.as_deref()
			.xpect_eq(Some("https://www.example.com/blog/logo.png"));
		document
			.older
			.as_deref()
			.xpect_eq(Some("https://www.example.com/blog/2025"));
		document
			.hub
			.as_deref()
			.xpect_eq(Some("https://hub.example.com/"));
		document
			.topic
			.as_deref()
			.xpect_eq(Some("https://www.example.com/blog/feed"));

		// one told of twice is the later of them, where the first stood
		let [one, two] = document.items.as_slice() else {
			panic!("two items");
		};
		one.title.as_deref().xpect_eq(Some("One again"));
		one.authors.xpect_eq(vec!["Ada Example".to_string()]);
		one.content.clone().xpect_none();
		one.attachments[0]
			.url
			.as_str()
			.xpect_eq("https://www.example.com/one.png");
		two.clone().xpect_eq(FeedItem {
			id: two.id.clone(),
			guid: Some("urn:2".into()),
			title: Some("Two bold".into()),
			url: Some("https://www.example.com/blog/2026/two".into()),
			content: Some(FeedText::Html("<p>Hi<br></p>".into())),
			authors: vec!["Bo Example".into()],
			categories: vec!["Music".into(), "words".into()],
			published: instant("2026-02-01T00:00:00Z"),
			updated: instant("2026-02-02T00:00:00Z"),
			attachments: vec![FeedAttachment {
				url: "https://www.example.com/blog/2026/two.mp3".into(),
				media_type: Some("audio/mpeg".into()),
				bytes: Some(5),
				seconds: None,
				title: Some("Sound".into()),
			}],
			..default()
		});
	}

	#[beet::test]
	fn reads_json_feed() {
		let document = read(
			r#"{
	"version": "https://jsonfeed.org/version/1", "title": "Notes",
	"home_page_url": "https://www.example.com/", "feed_url": "https://www.example.com/feeds/all",
	"next_url": "all?page=2", "icon": "/icon.png", "expired": true,
	"author": {"name": "Ada Example"},
	"hubs": [{"type": "rssCloud", "url": "https://no.example.com"}, {"type": "WebSub", "url": "https://hub.example.com/"}],
	"items": [
		{"id": 7, "url": "javascript:alert(1)", "external_url": "https://other.example.com/", "title": 5,
			"content_text": "Plain", "content_html": "<p>Rich</p>", "summary": "Short",
			"date_published": "2026-02-01T00:00:00Z", "date_modified": "soon", "tags": ["a", 1],
			"attachments": [{"url": "/a.mp3", "mime_type": "audio/mpeg", "size_in_bytes": 10, "duration_in_seconds": 90.5}, {"title": "no address"}]},
		{"id": "", "content_text": "discarded"}
	]
}"#,
		)
		.unwrap();
		document.about.is_finished.xpect_true();
		document.older.as_deref().xpect_eq(Some("all?page=2"));
		document
			.hub
			.as_deref()
			.xpect_eq(Some("https://hub.example.com/"));
		document.unread.len().xpect_eq(1);
		let [item] = document.items.as_slice() else {
			panic!("one item");
		};
		item.clone().xpect_eq(FeedItem {
			id: item.id.clone(),
			guid: Some("7".into()),
			title: Some("5".into()),
			external_url: Some("https://other.example.com/".into()),
			summary: Some(FeedText::Plain("Short".into())),
			content: Some(FeedText::Html("<p>Rich</p>".into())),
			authors: vec!["Ada Example".into()],
			categories: vec!["a".into()],
			published: instant("2026-02-01T00:00:00Z"),
			attachments: vec![FeedAttachment {
				url: "https://www.example.com/a.mp3".into(),
				media_type: Some("audio/mpeg".into()),
				bytes: Some(10),
				seconds: Some(90),
				title: None,
			}],
			..default()
		});
	}

	/// A guid that says it is no page is none, however it looks.
	#[beet::test]
	fn takes_a_guid_at_its_word() {
		let feed = r#"<rss><channel><item><title>x</title>
			<guid isPermaLink="false">https://www.example.com/3</guid>
		</item></channel></rss>"#;
		let item = read(feed).unwrap().items.remove(0);
		item.url.xpect_none();
		item.guid
			.as_deref()
			.xpect_eq(Some("https://www.example.com/3"));
	}

	/// What tells an item apart where its publisher gives it no id.
	#[beet::test]
	fn knows_an_item_without_a_guid() {
		let id = |item: &str| {
			let feed = format!(
				"<rss><channel><title>x</title><item>{item}</item></channel></rss>"
			);
			read(&feed).unwrap().items[0].id.clone()
		};
		let by_link =
			id("<link>https://www.example.com/1</link><title>a</title>");
		by_link.as_str().xpect_starts_with("news:");
		id("<link>https://www.example.com/1</link><title>b</title>")
			.xpect_eq(by_link);
		id("<title>a</title>").xpect_not_eq(id("<title>b</title>"));
	}

	fn read_rss(items: &str) -> FeedDocument {
		read(&format!(
			"<rss xmlns:media=\"http://search.yahoo.com/mrss/\"><channel>\
			 <title>x</title>{items}</channel></rss>"
		))
		.unwrap()
	}

	/// A link several items share tells none of them apart, so none is lost.
	#[beet::test]
	fn keeps_items_that_share_a_link() {
		let item = |title: &str, sound: &str| {
			format!(
				"<item><title>{title}</title>\
				 <link>https://www.example.com/</link>\
				 <enclosure url=\"/{sound}\"/></item>"
			)
		};
		let items = [
			item("a", "a.mp3"),
			item("b", "b.mp3"),
			item("b", "c.mp3"),
			item("b", "c.mp3"),
		]
		.concat();
		read_rss(&items).items.len().xpect_eq(3);
	}

	/// The namespace was first written without its slash (Media RSS, 2).
	#[beet::test]
	fn reads_media_by_its_old_namespace() {
		read(
			r#"<rss xmlns:media="http://search.yahoo.com/mrss"><channel>
			<item><media:content url="https://www.example.com/a.mp4"/></item>
		</channel></rss>"#,
		)
		.unwrap()
		.items[0]
			.attachments
			.len()
			.xpect_eq(1);
	}

	/// All but an item's description is plain text (RSS profile, 3.1).
	#[beet::test]
	fn reads_a_channel_description_as_text() {
		let document = read_rss(
			"<description>Nice &#x3C;gorilla&#x3E;, what's he weigh?</description>",
		);
		document
			.about
			.description
			.as_deref()
			.xpect_eq(Some("Nice <gorilla>, what's he weigh?"));
	}

	/// What a `media:content` says stands before its group, and a group before
	/// its item (Media RSS, 5).
	#[beet::test]
	fn reads_media_by_its_precedence() {
		let item = read_rss(
			r#"<item><title>x</title>
			<media:thumbnail url="/item.jpg"/>
			<media:title>Item's</media:title>
			<media:group>
				<media:description type="html">&lt;p&gt;Group's&lt;/p&gt;</media:description>
				<media:content url="/a.mp4">
					<media:thumbnail url="/content.jpg"/>
				</media:content>
				<media:content url="/b.mp4">
					<media:title type="html">&lt;b&gt;Own&lt;/b&gt;</media:title>
				</media:content>
			</media:group>
		</item>"#,
		)
		.items
		.remove(0);
		item.image
			.as_deref()
			.xpect_eq(Some("https://www.example.com/content.jpg"));
		item.summary
			.xpect_eq(Some(FeedText::Html("<p>Group's</p>".into())));
		item.attachments
			.iter()
			.map(|file| file.title.clone().unwrap())
			.collect::<Vec<_>>()
			.xpect_eq(vec!["Item's".to_string(), "Own".to_string()]);
	}

	#[beet::test]
	fn keeps_no_more_files_than_an_item_has_use_for() {
		let files = (0..1_000)
			.map(|number| format!("<enclosure url=\"/{number}\"/>"))
			.collect::<String>();
		read_rss(&format!("<item>{files}</item>")).items[0]
			.attachments
			.len()
			.xpect_eq(100);
	}

	/// An address with no `@` before its brackets is a name, brackets and all.
	#[beet::test]
	fn reads_an_author() {
		read_rss("<item><author>Bo Example (editor)</author></item>").items[0]
			.authors
			.xpect_eq(vec!["Bo Example (editor)".to_string()]);
	}

	/// A relation is a name, or the IANA address of that name (RFC 4287,
	/// 4.2.7.2), and no other address that ends in it.
	#[beet::test]
	fn takes_a_relation_by_its_whole_name() {
		let document = read(
			r#"<feed xmlns="http://www.w3.org/2005/Atom">
			<link rel="https://www.example.com/rel/next" href="/no"/>
			<link rel="http://www.iana.org/assignments/relation/hub" href="/hub"/>
		</feed>"#,
		)
		.unwrap();
		document.older.xpect_none();
		document
			.hub
			.as_deref()
			.xpect_eq(Some("https://www.example.com/hub"));
	}

	/// A feed that writes of web pages is none.
	#[beet::test]
	fn reads_a_feed_that_names_a_web_page() {
		read(
			"<?xml version='1.0'?><!-- <html> --><rss><channel>\
			 <description><![CDATA[<!DOCTYPE html><html>]]></description>\
			 </channel></rss>",
		)
		.xpect_ok();
		read("<?xml version='1.0'?> <!-- a --> <HTML></HTML>")
			.unwrap_err()
			.to_string()
			.xpect_contains("a web page");
	}

	/// Ids too long for a float stay apart, and an item's own authors stand
	/// though they give no name.
	#[beet::test]
	fn reads_json_ids_and_authors_as_written() {
		let document = read(
			r#"{"version": "https://jsonfeed.org/version/1.1", "title": "x",
			"authors": [{"name": "Ada Example"}],
			"items": [
				{"id": 18446744073709551000, "authors": [{"url": "https://www.example.com/bo"}]},
				{"id": 18446744073709551001}
			]}"#,
		)
		.unwrap();
		document.items.len().xpect_eq(2);
		document.items[0]
			.guid
			.as_deref()
			.xpect_eq(Some("18446744073709551000"));
		document.items[0].authors.xpect_eq(Vec::<String>::new());
		document.items[1]
			.authors
			.xpect_eq(vec!["Ada Example".to_string()]);
	}

	#[beet::test]
	fn says_what_is_no_feed() {
		let shown = "private words";
		for (text, said) in [
			("", "it is empty"),
			("private words", "some other text"),
			("<!DOCTYPE html><p>private words", "a web page"),
			("<rss><channel>private words</rss>", "not well-formed"),
			("<rss>private words</rss>", "no channel"),
			("<opml>private words</opml>", "some other kind"),
			(
				"<rdf:RDF xmlns:rdf='http://www.w3.org/1999/02/22-rdf-syntax-ns#'/>",
				"RSS 1.0",
			),
			(
				"<feed xmlns='http://purl.org/atom/ns#'>private words</feed>",
				"before Atom 1.0",
			),
			("{\"private words\": 1", "does not parse"),
			("{\"private words\": 1}", "some other kind"),
		] {
			let error = read(text).unwrap_err().to_string();
			error.as_str().xpect_contains(said);
			error.xnot().xpect_contains(shown);
		}
	}
}
