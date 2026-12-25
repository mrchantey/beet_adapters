//! [`FeedNode`], an element of a feed told by its namespace, and the text a
//! feed's bytes are.
use beet::prelude::*;
use std::sync::Arc;

/// Whose element one is: RSS has its own outside any namespace and Atom in one,
/// so an element is the format's own where it is of the root's
/// ([RSS, extending](https://www.rssboard.org/rss-specification)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FeedNamespace {
	Own,
	Atom,
	Content,
	Dublin,
	Media,
	Podcast,
	Other,
}

impl FeedNamespace {
	pub const ATOM: &'static str = "http://www.w3.org/2005/Atom";

	/// Media RSS's before its slash was added, which old feeds still declare
	/// ([Media RSS, 2](https://www.rssboard.org/media-rss)).
	const OLD_MEDIA: &'static str = "http://search.yahoo.com/mrss";

	/// Each beside the prefix it is written with, by the
	/// [RSS profile, 5](https://www.rssboard.org/rss-profile), [Media RSS,
	/// 3](https://www.rssboard.org/media-rss) and
	/// [Apple](https://podcasters.apple.com/support/823-podcast-requirements).
	const KNOWN: [(&'static str, &'static str, Self); 5] = [
		("atom", Self::ATOM, Self::Atom),
		(
			"content",
			"http://purl.org/rss/1.0/modules/content/",
			Self::Content,
		),
		("dc", "http://purl.org/dc/elements/1.1/", Self::Dublin),
		("media", "http://search.yahoo.com/mrss/", Self::Media),
		(
			"itunes",
			"http://www.itunes.com/dtds/podcast-1.0.dtd",
			Self::Podcast,
		),
	];
}

/// The most namespace declarations in scope at once, each element's name being
/// looked for among them.
const MOST_PREFIXES: usize = 64;

/// What an element has from those around it.
#[derive(Debug, Default, Clone)]
struct FeedScope {
	/// The namespace of the root.
	own: SmolStr,
	/// Each prefix declared and its namespace, the nearest last. The default
	/// one's is empty.
	prefixes: Vec<(SmolStr, SmolStr)>,
	/// What a relative address is resolved by.
	base: Option<Url>,
	/// `xml:lang`.
	language: Option<SmolStr>,
}

impl FeedScope {
	/// This within `element`.
	fn within(self: &Arc<Self>, element: &BsxElement) -> Arc<Self> {
		let declares = element.attributes.iter().any(|attribute| {
			attribute.key.starts_with("xmlns")
				|| attribute.key.starts_with("xml:")
		});
		if !declares {
			return self.clone();
		}
		let mut scope = Self::clone(self);
		for attribute in &element.attributes {
			let AttrValue::Str(value) = &attribute.value else {
				continue;
			};
			let value = value.trim();
			match attribute.key.as_str() {
				"xmlns" => scope.declare("", value),
				"xml:base" => scope.base = scope.resolve(value),
				"xml:lang" => scope.language = Some(value.into()),
				key => {
					if let Some(prefix) = key.strip_prefix("xmlns:") {
						scope.declare(prefix, value);
					}
				}
			}
		}
		Arc::new(scope)
	}

	fn declare(&mut self, prefix: &str, uri: &str) {
		if self.prefixes.len() < MOST_PREFIXES {
			self.prefixes.push((prefix.into(), uri.into()));
		}
	}

	/// The namespace `tag` is written in, empty for none.
	fn uri(&self, tag: &str) -> Option<&str> {
		let prefix = tag.split_once(':').map_or("", |(prefix, _)| prefix);
		let declared = self
			.prefixes
			.iter()
			.rev()
			.find(|(name, _)| name == prefix)
			.map(|(_, uri)| uri.as_str());
		match prefix {
			"" => declared.or(Some("")),
			_ => declared,
		}
	}

	fn namespace(&self, tag: &str) -> FeedNamespace {
		let known = |is_it: &dyn Fn(&str, &str) -> bool| {
			FeedNamespace::KNOWN
				.iter()
				.find(|(prefix, uri, _)| is_it(prefix, uri))
				.map_or(FeedNamespace::Other, |(_, _, namespace)| *namespace)
		};
		match self.uri(tag) {
			Some(uri) if uri == self.own => FeedNamespace::Own,
			Some(FeedNamespace::OLD_MEDIA) => FeedNamespace::Media,
			Some(uri) => known(&|_, known| known == uri),
			// a prefix nobody declared is taken for the one it is always
			// written as
			None => {
				let written = tag.split_once(':').map(|(prefix, _)| prefix);
				known(&|prefix, _| Some(prefix) == written)
			}
		}
	}

	fn resolve(&self, address: &str) -> Option<Url> {
		FeedAddresses::resolve(self.base.as_ref(), address)
			.and_then(|address| Url::parse(address).ok())
	}
}

/// An element of a feed, and what is in scope in it.
#[derive(Clone)]
pub(crate) struct FeedNode<'a> {
	element: &'a BsxElement,
	scope: Arc<FeedScope>,
}

impl<'a> FeedNode<'a> {
	/// The deepest a feed is nested, far beyond what any markup needs.
	const DEEPEST: usize = 200;

	/// Whether `text` opens as a web page does, whatever stands before it.
	pub fn is_web_page(text: &str) -> bool {
		let mut rest = text.trim_start();
		loop {
			let skipped = [("<?", "?>"), ("<!--", "-->")]
				.into_iter()
				.find(|(open, _)| rest.starts_with(open));
			let Some((open, close)) = skipped else {
				break;
			};
			rest = rest[open.len()..]
				.split_once(close)
				.map_or("", |(_, after)| after)
				.trim_start();
		}
		["<!doctype html", "<html"].into_iter().any(|start| {
			rest.get(..start.len())
				.is_some_and(|found| found.eq_ignore_ascii_case(start))
		})
	}

	/// The root of `xml`, relative addresses in it resolved by `base` until it
	/// names another.
	pub fn root(element: &'a BsxElement, base: Option<Url>) -> Self {
		let mut scope = Arc::new(FeedScope { base, ..default() })
			.within(element)
			.xmap(Arc::unwrap_or_clone);
		scope.own = scope.uri(&element.tag).unwrap_or_default().into();
		Self {
			element,
			scope: Arc::new(scope),
		}
	}

	/// Read `xml`, which is a stranger's.
	///
	/// # Errors
	/// Errors where it is no xml, or is nested deeper than anything means to
	/// be, saying where and quoting nothing.
	pub fn parse(xml: &str) -> Result<BsxElement> {
		if Self::is_nested_beyond(xml, Self::DEEPEST) {
			bevybail!("its markup is nested over {} deep", Self::DEEPEST);
		}
		BsxElement::parse_xml(xml)
			.map_err(|_| bevyhow!("it is not well-formed xml"))
	}

	/// Whether elements stand more than `deepest` within one another, asked
	/// before a parser that goes as deep as its document does.
	fn is_nested_beyond(xml: &str, deepest: usize) -> bool {
		let mut depth = 0_usize;
		let mut rest = xml;
		while let Some(start) = rest.find('<') {
			rest = &rest[start + 1..];
			// each as the parser takes it: a close is looked for past its
			// opening, and any other `<!` ends at the first `>`
			let skipped =
				[("!--", "-->"), ("![CDATA[", "]]>"), ("?", "?>"), ("!", ">")]
					.into_iter()
					.find(|(open, _)| rest.starts_with(open));
			if let Some((open, close)) = skipped {
				rest = rest[open.len()..]
					.split_once(close)
					.map_or("", |(_, after)| after);
				continue;
			}
			if rest.starts_with('/') {
				depth = depth.saturating_sub(1);
			} else {
				depth += 1;
				if depth > deepest {
					return true;
				}
				// a `/>` in a quoted value closes nothing
				let mut quote = None;
				let end = rest.char_indices().find(|(_, ch)| match quote {
					Some(open) => {
						if open == *ch {
							quote = None;
						}
						false
					}
					None if matches!(ch, '"' | '\'') => {
						quote = Some(*ch);
						false
					}
					None => *ch == '>',
				});
				let end = end.map_or(rest.len(), |(end, _)| end);
				if rest[..end].ends_with('/') {
					depth -= 1;
				}
				rest = &rest[end..];
			}
		}
		false
	}

	pub fn namespace(&self) -> FeedNamespace {
		self.scope.namespace(&self.element.tag)
	}

	pub fn local_name(&self) -> &'a str { self.element.local_name() }

	/// The namespace of the root, empty where it has none.
	pub fn root_uri(&self) -> &str { &self.scope.own }

	pub fn language(&self) -> Option<SmolStr> { self.scope.language.clone() }

	pub fn children(&self) -> impl Iterator<Item = FeedNode<'a>> + '_ {
		self.element.elements().map(|element| FeedNode {
			element,
			scope: self.scope.within(element),
		})
	}

	/// Its children of one name.
	pub fn each<'b>(
		&'b self,
		namespace: FeedNamespace,
		name: &'b str,
	) -> impl Iterator<Item = FeedNode<'a>> + 'b {
		self.children().filter(move |child| {
			child.local_name() == name && child.namespace() == namespace
		})
	}

	pub fn child(
		&self,
		namespace: FeedNamespace,
		name: &str,
	) -> Option<FeedNode<'a>> {
		self.each(namespace, name).next()
	}

	/// What is written in it, `None` for nothing.
	pub fn text(&self) -> Option<String> {
		self.element
			.text()
			.trim()
			.xmap(|text| (!text.is_empty()).then(|| text.to_string()))
	}

	/// The text of a child, `None` where it is not there or says nothing.
	pub fn text_of(
		&self,
		namespace: FeedNamespace,
		name: &str,
	) -> Option<String> {
		self.each(namespace, name).find_map(|child| child.text())
	}

	/// An attribute of no namespace, `None` where it says nothing.
	pub fn attribute(&self, name: &str) -> Option<&'a str> {
		self.element
			.attribute(name)
			.map(str::trim)
			.filter(|value| !value.is_empty())
	}

	/// `address`, as it is written in this element, whole.
	pub fn resolve(&self, address: &str) -> Option<SmolStr> {
		FeedAddresses::resolve(self.scope.base.as_ref(), address)
	}

	/// The page at `address`, as [`FeedAddresses::page`].
	pub fn page(&self, address: &str) -> Option<SmolStr> {
		FeedAddresses::page(self.scope.base.as_ref(), address)
	}

	/// This element with `base` for one that has none.
	pub fn with_base(mut self, base: Option<Url>) -> Self {
		if self.scope.base.is_none() {
			Arc::make_mut(&mut self.scope).base = base;
		}
		self
	}

	/// What is within it as html, its prefixes dropped, ie of the `div` of an
	/// `xhtml` text.
	pub fn inner_html(&self) -> String {
		let mut html = String::new();
		Self::write_html(&self.element.children, &mut html);
		html
	}

	fn write_html(nodes: &[BsxNode], html: &mut String) {
		for node in nodes {
			match node {
				BsxNode::Text(text) | BsxNode::CData(text) => {
					html.push_str(&html_ext::escape_xml_text(text));
				}
				BsxNode::Element(element) => {
					let name = element.local_name();
					html.push('<');
					html.push_str(name);
					for attribute in &element.attributes {
						let AttrValue::Str(value) = &attribute.value else {
							continue;
						};
						if attribute.key.contains(':')
							|| attribute.key == "xmlns"
						{
							continue;
						}
						let value = html_ext::escape_xml_attribute(value);
						html.push_str(&format!(
							" {}=\"{value}\"",
							attribute.key
						));
					}
					html.push('>');
					if html_ext::VOID_ELEMENTS.contains(&name) {
						continue;
					}
					Self::write_html(&element.children, html);
					html.push_str(&format!("</{name}>"));
				}
				_ => {}
			}
		}
	}
}

/// How the addresses in a feed are read.
pub(crate) struct FeedAddresses;

impl FeedAddresses {
	/// `address` whole, by `base` where it is relative, `None` where it is
	/// relative to nothing known.
	pub fn resolve(base: Option<&Url>, address: &str) -> Option<SmolStr> {
		let address = address.trim();
		if address.is_empty() || address.chars().any(char::is_control) {
			return None;
		}
		// one whole already stays as its publisher wrote it
		if let Some((scheme, _)) = address.split_once(':')
			&& scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
			&& scheme.chars().all(|ch| {
				ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')
			}) {
			return Some(address.into());
		}
		let base = base?;
		if address.starts_with("//") {
			return Some(
				format!("{}:{address}", base.scheme().as_str()).into(),
			);
		}
		base.join(Url::parse(address).ok()?)
			.to_string()
			.xmap(SmolStr::from)
			.xsome()
	}

	/// The same for a page to open, never one of a scheme that runs, ie
	/// `javascript:`.
	pub fn page(base: Option<&Url>, address: &str) -> Option<SmolStr> {
		Self::resolve(base, address).filter(|address| Self::is_web(address))
	}

	/// Whether `address` is asked for over http.
	pub fn is_web(address: &str) -> bool {
		address.split_once("://").is_some_and(|(scheme, _)| {
			scheme.eq_ignore_ascii_case("https")
				|| scheme.eq_ignore_ascii_case("http")
		})
	}
}

/// Reads the bytes of a feed as text.
pub(crate) struct FeedBytes;

impl FeedBytes {
	/// The text of `body`, by its byte order mark, what the answer says it is,
	/// and what the document says it is, in that order
	/// ([RFC 7303, 3](https://www.rfc-editor.org/rfc/rfc7303.txt)).
	///
	/// A byte that is none of its encoding's is read as `�`, so it costs a
	/// character and not the feed.
	///
	/// # Errors
	/// Errors naming an encoding that is not read.
	pub fn decode(body: &[u8], content_type: Option<&str>) -> Result<String> {
		// 1. the mark, or the shape of a `<` without one
		match body {
			[0xEF, 0xBB, 0xBF, rest @ ..] => {
				return String::from_utf8_lossy(rest).into_owned().xok();
			}
			[0xFE, 0xFF, rest @ ..] => {
				return Self::utf16(rest, u16::from_be_bytes).xok();
			}
			[0xFF, 0xFE, rest @ ..] => {
				return Self::utf16(rest, u16::from_le_bytes).xok();
			}
			[0, b'<', ..] => {
				return Self::utf16(body, u16::from_be_bytes).xok();
			}
			[b'<', 0, ..] => {
				return Self::utf16(body, u16::from_le_bytes).xok();
			}
			_ => {}
		}
		// 2. its name
		let charset = content_type
			.and_then(Self::charset)
			.or_else(|| Self::declared(body))
			.unwrap_or_else(|| "utf-8".into());
		match charset.to_ascii_lowercase().as_str() {
			// text without a mark that says it is utf-16 is told by its first
			// character, above, so this one is not
			"utf-8" | "utf8" | "us-ascii" | "ascii" | "utf-16" => {
				String::from_utf8_lossy(body).into_owned()
			}
			// each byte is the character of its number
			"iso-8859-1" | "iso8859-1" | "latin1" => {
				body.iter().map(|byte| char::from(*byte)).collect()
			}
			_ => bevybail!(
				"it is written in an encoding that is not read, `{}`: UTF-8, \
				 UTF-16 and ISO-8859-1 are",
				charset.chars().take(40).collect::<String>()
			),
		}
		.xok()
	}

	fn utf16(bytes: &[u8], read: fn([u8; 2]) -> u16) -> String {
		let units = bytes
			.chunks_exact(2)
			.map(|pair| read([pair[0], pair[1]]))
			.collect::<Vec<_>>();
		String::from_utf16_lossy(&units)
	}

	/// The `charset` of a media type.
	fn charset(content_type: &str) -> Option<String> {
		content_type.split(';').skip(1).find_map(|param| {
			let (name, value) = param.split_once('=')?;
			name.trim()
				.eq_ignore_ascii_case("charset")
				.then(|| value.trim().trim_matches(['"', '\'']).to_string())
				.filter(|value| !value.is_empty())
		})
	}

	/// The `encoding` of an xml declaration.
	fn declared(body: &[u8]) -> Option<String> {
		let start = body.get(..body.len().min(200))?;
		let start = String::from_utf8_lossy(start);
		let declaration = start.trim_start().strip_prefix("<?xml")?;
		let (declaration, _) = declaration.split_once("?>")?;
		let (_, value) = declaration.split_once("encoding")?;
		let value = value.trim_start().strip_prefix('=')?.trim_start();
		let quote =
			value.chars().next().filter(|ch| matches!(ch, '"' | '\''))?;
		value[1..]
			.split_once(quote)
			.map(|(value, _)| value.trim().to_string())
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// Every name is looked for among the declarations in scope, so a file
	/// that declares without end is heeded only so far.
	#[beet::test]
	fn heeds_only_so_many_namespaces() {
		let declarations = (0..MOST_PREFIXES)
			.map(|number| format!(" xmlns:p{number}=\"urn:{number}\""))
			.collect::<String>();
		let root = FeedNode::parse(&format!(
			"<rss{declarations} xmlns:m=\"http://search.yahoo.com/mrss/\">\
			 <m:title>x</m:title></rss>"
		))
		.unwrap();
		FeedNode::root(&root, None)
			.child(FeedNamespace::Media, "title")
			.is_none()
			.xpect_true();
	}

	#[beet::test]
	fn tells_elements_by_namespace() {
		let xml = r#"<rss xmlns:m="http://search.yahoo.com/mrss/">
			<title>own</title>
			<m:title>media</m:title>
			<itunes:title>undeclared</itunes:title>
			<x:title xmlns:x="https://www.example.com/ns">other</x:title>
			<link xmlns="http://www.w3.org/2005/Atom">atom</link>
		</rss>"#;
		let root = FeedNode::parse(xml).unwrap();
		let root = FeedNode::root(&root, None);
		root.children()
			.map(|child| (child.text().unwrap(), child.namespace()))
			.collect::<Vec<_>>()
			.xpect_eq(vec![
				("own".into(), FeedNamespace::Own),
				("media".into(), FeedNamespace::Media),
				("undeclared".into(), FeedNamespace::Podcast),
				("other".into(), FeedNamespace::Other),
				("atom".into(), FeedNamespace::Atom),
			]);
		root.text_of(FeedNamespace::Own, "title")
			.xpect_eq(Some("own".into()));
	}

	#[beet::test]
	fn resolves_addresses() {
		let base = Url::parse("https://www.example.com/blog/feed.xml").unwrap();
		for (address, whole) in [
			("one?a=1", Some("https://www.example.com/blog/one?a=1")),
			("/two", Some("https://www.example.com/two")),
			("//cdn.example.com/x", Some("https://cdn.example.com/x")),
			("HTTP://Example.com/%41 b", Some("HTTP://Example.com/%41 b")),
			("mailto:a@example.com", Some("mailto:a@example.com")),
			("", None),
			("a\nb", None),
		] {
			FeedAddresses::resolve(Some(&base), address)
				.as_deref()
				.xpect_eq(whole);
		}
		FeedAddresses::resolve(None, "/two").xpect_none();
		FeedAddresses::page(Some(&base), "javascript:alert(1)").xpect_none();
	}

	#[beet::test]
	fn refuses_what_nests_without_end() {
		let nested = |depth: usize| {
			format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth))
		};
		FeedNode::parse(&nested(200)).xpect_ok();
		FeedNode::parse(&nested(100_000))
			.unwrap_err()
			.to_string()
			.xpect_contains("nested over 200 deep");
		// what the parser reads as one thing hides no element from the count
		let deep = nested(100_000);
		for hidden in [
			format!("<!x <!--a>{deep}-->"),
			format!("<a>{}", "<!d </><a>".repeat(100_000)),
			format!("<!--><![CDATA[-->{deep}]]>"),
			format!("<?><![CDATA[?>{deep}]]>"),
		] {
			FeedNode::parse(&hidden)
				.unwrap_err()
				.to_string()
				.xpect_contains("nested over 200 deep");
		}
		// siblings are beside one another, however each is closed
		let beside = "<b c='/>'>x</b><b/><!-- <b> --><![CDATA[<b>]]>";
		FeedNode::parse(&format!("<a>{}</a>", beside.repeat(500))).xpect_ok();
	}

	#[beet::test]
	fn reads_each_encoding() {
		let wide = |text: &str, write: fn(u16) -> [u8; 2]| {
			text.encode_utf16().flat_map(write).collect::<Vec<_>>()
		};
		let text = "<a>café</a>";
		let latin =
			"<?xml version='1.0' encoding='ISO-8859-1'?><a>caf\u{e9}</a>"
				.chars()
				.map(|ch| ch as u8)
				.collect::<Vec<_>>();
		for (bytes, content_type) in [
			(text.as_bytes().to_vec(), None),
			(["\u{feff}", text].concat().into_bytes(), None),
			(wide(&["\u{feff}", text].concat(), u16::to_be_bytes), None),
			(
				wide(text, u16::to_le_bytes),
				Some("text/xml; charset=utf-16"),
			),
			(latin.clone(), None),
			(
				text.chars().map(|ch| ch as u8).collect(),
				Some("application/rss+xml; Charset=\"iso-8859-1\""),
			),
		] {
			FeedBytes::decode(&bytes, content_type)
				.unwrap()
				.xpect_contains(text);
		}
		FeedBytes::decode(&latin, Some("text/xml; charset=windows-1252"))
			.unwrap_err()
			.to_string()
			.xpect_contains("`windows-1252`");
	}

	#[beet::test]
	fn writes_xhtml_as_html() {
		let xml = r#"<div xmlns:h="http://www.w3.org/1999/xhtml">
			<h:p class="a &quot;b&quot;" xml:lang="en">1 &lt; 2<h:br/></h:p>
		</div>"#;
		FeedNode::root(&FeedNode::parse(xml).unwrap(), None)
			.inner_html()
			.trim()
			.xpect_eq("<p class=\"a &quot;b&quot;\">1 &lt; 2<br></p>");
	}
}
