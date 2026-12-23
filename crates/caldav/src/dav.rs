//! WebDAV's xml: the properties of a resource and of what is in it
//! ([RFC 4918](https://www.rfc-editor.org/rfc/rfc4918)).
use beet::prelude::*;

/// Asks written as xml.
pub(crate) struct DavXml;

impl DavXml {
	/// `body` in `tag`, which is in CalDAV's names where it begins `C:` and in
	/// WebDAV's own where it begins `D:`.
	pub fn document(tag: &str, body: &str) -> String {
		format!(
			"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<{tag} \
			 xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\">\
			 {body}</{tag}>"
		)
	}

	/// Asks for these properties.
	pub fn props(names: &[&str]) -> String {
		let names = names
			.iter()
			.map(|name| format!("<{name}/>"))
			.collect::<String>();
		format!("<D:prop>{names}</D:prop>")
	}

	pub fn escape(text: &str) -> String {
		text.replace('&', "&amp;")
			.replace('<', "&lt;")
			.replace('>', "&gt;")
			.replace('"', "&quot;")
	}

	/// From the first second within a time up to the last, as an xml element
	/// says it, never less than asked for.
	pub fn range(during: &beet::prelude::TimeRange) -> String {
		let since = during.since.millis().div_euclid(1_000);
		let until = (during.until.millis() + 999).div_euclid(1_000);
		// one of no length is no range
		let until = until.max(since + 1);
		let write = |secs| {
			Timestamp::from_secs(secs)
				.format_iso8601_secs()
				.replace(['-', ':'], "")
		};
		format!("start=\"{}\" end=\"{}\"", write(since), write(until))
	}
}

/// A `207`, each resource apart.
#[derive(Debug, Default)]
pub(crate) struct Multistatus {
	pub responses: Vec<DavResponse>,
	/// What to read on from, where the changes of a collection were asked for.
	pub sync_token: Option<SmolStr>,
}

#[derive(Debug)]
pub(crate) struct DavResponse {
	pub place: Url,
	/// What came of the resource as a whole, none where only its properties
	/// have one.
	pub status: Option<u16>,
	/// Each property it has, one it lacks or that may not be seen being left
	/// out.
	props: Vec<BsxElement>,
}

impl Multistatus {
	/// `None` where `body` is no such answer.
	pub fn parse(body: &[u8]) -> Option<Self> {
		let body = core::str::from_utf8(body).ok()?;
		let root = BsxElement::parse_xml(body).ok()?;
		if root.local_name() != "multistatus" {
			return None;
		}
		Self {
			responses: root
				.children_named("response")
				.flat_map(DavResponse::parse)
				.collect(),
			sync_token: root
				.text_at("sync-token")
				.filter(|token| !token.is_empty())
				.map(SmolStr::new),
		}
		.xsome()
	}
}

impl DavResponse {
	/// One for each `href`, several being named together where one status is
	/// all there is to say of them.
	fn parse(response: &BsxElement) -> Vec<Self> {
		let status = |element: &BsxElement| {
			element.text_at("status")?.split(' ').nth(1)?.parse().ok()
		};
		let props = response
			.children_named("propstat")
			.filter(|props| {
				status(props).is_none_or(|status: u16| status / 100 == 2)
			})
			.filter_map(|props| props.child("prop"))
			.flat_map(|props| props.elements().cloned())
			.collect::<Vec<_>>();
		response
			.children_named("href")
			.filter_map(|href| {
				Self {
					place: Url::parse(href.text().trim()).ok()?,
					status: status(response),
					props: props.clone(),
				}
				.xsome()
			})
			.collect()
	}

	pub fn prop(&self, name: &str) -> Option<&BsxElement> {
		self.props.iter().find(|prop| prop.local_name() == name)
	}

	/// The words of a property, `None` where there are none.
	pub fn text(&self, name: &str) -> Option<String> {
		self.prop(name)
			.map(BsxElement::text)
			.filter(|text| !text.trim().is_empty())
	}

	/// Each address a property holds.
	pub fn hrefs(&self, name: &str) -> Vec<String> {
		self.prop(name)
			.into_iter()
			.flat_map(|prop| prop.children_named("href"))
			.map(|href| href.text().trim().to_string())
			.collect()
	}

	/// Whether a property holds an element of this name, however deep.
	pub fn holds(&self, name: &str, element: &str) -> bool {
		self.prop(name)
			.is_some_and(|prop| prop.find(element).is_some())
	}

	/// What tells one state of the resource from another. One marked weak by
	/// whatever packed the answer on its way is still the server's own.
	pub fn etag(&self) -> Option<SmolStr> {
		self.text("getetag").map(|etag| Self::strong(&etag))
	}

	pub fn strong(etag: &str) -> SmolStr {
		let etag = etag.trim();
		etag.strip_prefix("W/").unwrap_or(etag).into()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// The answer of RFC 4791, §7.8.1, shortened, and its text as two servers
	/// write it.
	#[beet::test]
	fn reads_each_resource() {
		let text = "BEGIN:VCALENDAR\nSUMMARY:Bread &amp; jam\nEND:VCALENDAR";
		let cdata =
			"<![CDATA[BEGIN:VCALENDAR\nSUMMARY:Bread & jam\nEND:VCALENDAR]]>";
		for data in [text, &text.replace('\n', "&#13;\n"), cdata] {
			let body = format!(
				"<?xml version=\"1.0\" encoding=\"utf-8\" ?>\n\
				 <D:multistatus xmlns:D=\"DAV:\" \
				 xmlns:C=\"urn:ietf:params:xml:ns:caldav\">\n\
				 <D:response>\n\
				 <D:href>http://cal.example.com/bernard/work/abcd2.ics</D:href>\n\
				 <D:propstat><D:prop>\n\
				 <D:getetag>\"fffff-abcd2\"</D:getetag>\n\
				 <C:calendar-data>{data}</C:calendar-data>\n\
				 </D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>\n\
				 <D:propstat><D:prop><D:displayname/></D:prop>\
				 <D:status>HTTP/1.1 404 Not Found</D:status></D:propstat>\n\
				 </D:response>\n\
				 <D:response><D:href>/bernard/work/abcd%203.ics</D:href>\
				 <D:status>HTTP/1.1 404 Not Found</D:status></D:response>\n\
				 <D:sync-token>http://example.com/ns/sync/1234</D:sync-token>\n\
				 </D:multistatus>"
			);
			let found = Multistatus::parse(body.as_bytes()).unwrap();
			let [one, other] = found.responses.as_slice() else {
				panic!("{found:?}");
			};
			one.etag().unwrap().as_str().xpect_eq("\"fffff-abcd2\"");
			one.prop("displayname").is_none().xpect_true();
			one.text("calendar-data")
				.unwrap()
				.lines()
				.map(str::trim_end)
				.collect::<Vec<_>>()
				.join("\n")
				.as_str()
				.xpect_eq(
					"BEGIN:VCALENDAR\nSUMMARY:Bread & jam\nEND:VCALENDAR",
				);
			other.status.xpect_eq(Some(404));
			other.place.last_segment().unwrap().xpect_eq("abcd 3.ics");
			found
				.sync_token
				.unwrap()
				.as_str()
				.xpect_eq("http://example.com/ns/sync/1234");
		}
		Multistatus::parse(b"<html>Harvest</html>")
			.is_none()
			.xpect_true();
	}
}
