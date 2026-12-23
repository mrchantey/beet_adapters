//! [`AtlassianDocument`], what Jira keeps a description as.
use beet::prelude::*;
use serde_json::Value as Json;
use serde_json::json;

/// Text as the
/// [Atlassian Document Format](https://developer.atlassian.com/cloud/jira/platform/apis/document/structure/)
/// holds it, a tree of nodes.
pub(crate) struct AtlassianDocument;

impl AtlassianDocument {
	/// `text` as a document, a paragraph for each part a blank line ends.
	pub fn write(text: &str) -> Json {
		let text = text.replace("\r\n", "\n");
		let paragraphs = text
			.split("\n\n")
			.map(|paragraph| paragraph.trim_matches('\n'))
			.filter(|paragraph| !paragraph.is_empty())
			.map(|paragraph| {
				json!({ "type": "paragraph", "content": Self::lines(paragraph) })
			})
			.collect::<Vec<_>>();
		json!({ "type": "doc", "version": 1, "content": paragraphs })
	}

	/// The lines of a paragraph with a break between each, a node of text
	/// never being empty.
	fn lines(paragraph: &str) -> Vec<Json> {
		paragraph
			.split('\n')
			.enumerate()
			.flat_map(|(i, line)| {
				let line_break =
					(i > 0).then(|| json!({ "type": "hardBreak" }));
				let text = (!line.is_empty())
					.then(|| json!({ "type": "text", "text": line }));
				line_break.into_iter().chain(text)
			})
			.collect()
	}

	/// The words of `node` and of all within it, empty where there is none.
	pub fn read(node: &Json) -> String {
		let attribute =
			|name: &str| node["attrs"][name].as_str().unwrap_or_default();
		match node["type"].as_str().unwrap_or_default() {
			"text" => node["text"].as_str().unwrap_or_default().into(),
			"hardBreak" => "\n".into(),
			"mention" => match attribute("text") {
				"" => format!("@{}", attribute("id")),
				name => name.into(),
			},
			"emoji" => match attribute("text") {
				"" => attribute("shortName").into(),
				text => text.into(),
			},
			"status" => attribute("text").into(),
			"inlineCard" | "blockCard" | "embedCard" => attribute("url").into(),
			"date" => Self::day(attribute("timestamp")),
			// what holds words holds them side by side, spaces and all
			"paragraph" | "heading" | "codeBlock" | "taskItem"
			| "decisionItem" | "caption" => Self::within(node).collect(),
			// the title over what folds away is words too
			"expand" | "nestedExpand" => [attribute("title").to_string()]
				.into_iter()
				.chain(Self::within(node))
				.filter(|text| !text.is_empty())
				.collect::<Vec<_>>()
				.join("\n"),
			kind => {
				let between = match kind {
					"doc" => "\n\n",
					"tableRow" => "\t",
					_ => "\n",
				};
				Self::within(node)
					.filter(|text| !text.is_empty())
					.collect::<Vec<_>>()
					.join(between)
			}
		}
	}

	fn within(node: &Json) -> impl Iterator<Item = String> {
		node["content"]
			.as_array()
			.into_iter()
			.flatten()
			.map(Self::read)
	}

	/// The day of a [date](https://developer.atlassian.com/cloud/jira/platform/apis/document/nodes/date/),
	/// whose time is in seconds by its page and in milliseconds by the editor.
	fn day(timestamp: &str) -> String {
		/// In seconds the year 5138, in milliseconds 1973.
		const MILLIS: i64 = 100_000_000_000;
		match timestamp.parse::<i64>() {
			Ok(millis) if millis >= MILLIS => Timestamp::from_millis(millis),
			Ok(secs) if secs >= 0 => Timestamp::from_millis(secs * 1_000),
			_ => return timestamp.into(),
		}
		.format_iso8601()
		.chars()
		.take_while(|char| *char != 'T')
		.collect()
	}
}

#[cfg(test)]
mod test {
	use super::*;

	/// What is written is read back, the blank lines past one left out.
	#[beet::test]
	fn reads_what_it_writes() {
		let read =
			|text| AtlassianDocument::read(&AtlassianDocument::write(text));
		read("Before noon.").xpect_eq("Before noon.");
		read("Bring:\ngloves\n\n\nand a hat\r\n")
			.xpect_eq("Bring:\ngloves\n\nand a hat");
		read("").xpect_eq("");
		AtlassianDocument::write("a\nb").xpect_eq(json!({
			"type": "doc",
			"version": 1,
			"content": [{ "type": "paragraph", "content": [
				{ "type": "text", "text": "a" },
				{ "type": "hardBreak" },
				{ "type": "text", "text": "b" },
			]}],
		}));
	}

	/// The inline nodes are those of their own pages.
	#[beet::test]
	fn reads_what_people_write() {
		let text = |text: &str| json!({ "type": "text", "text": text });
		let paragraph =
			|content: Json| json!({ "type": "paragraph", "content": content });
		let cell = |words: &str| json!({ "type": "tableCell", "content": [paragraph(json!([text(words)]))] });
		let item = |words: &str| json!({ "type": "listItem", "content": [paragraph(json!([text(words)]))] });
		AtlassianDocument::read(&json!({ "type": "doc", "version": 1, "content": [
			{ "type": "heading", "attrs": { "level": 1 }, "content": [text("Plan")] },
			paragraph(json!([
				text("Ask "),
				{ "type": "mention", "attrs": { "id": "1", "text": "@Wren" } },
				text(" by "),
				{ "type": "date", "attrs": { "timestamp": "1582152559" } },
				text(" "),
				{ "type": "emoji", "attrs": { "shortName": ":grinning:", "text": "😀" } },
			])),
			{ "type": "mediaSingle", "content": [{ "type": "media", "attrs": { "id": "2" } }] },
			{ "type": "bulletList", "content": [item("beds"), item("paths")] },
			{ "type": "table", "content": [
				{ "type": "tableRow", "content": [cell("a"), cell("b")] },
				{ "type": "tableRow", "content": [cell("c"), cell("d")] },
			]},
			paragraph(json!([{ "type": "inlineCard", "attrs": { "url": "https://atlassian.com" } }])),
		]}))
		.xpect_eq(
			"Plan\n\nAsk @Wren by 2020-02-19 😀\n\nbeds\npaths\n\na\tb\nc\td\n\n\
			 https://atlassian.com",
		);
		AtlassianDocument::read(&Json::Null).xpect_eq("");
		AtlassianDocument::read(
			&json!({ "type": "date", "attrs": { "timestamp": "1582152559000" } }),
		)
		.xpect_eq("2020-02-19");
	}

	/// Which nodes hold words side by side, and which have a title, by the
	/// [JSON schema](https://www.npmjs.com/package/@atlaskit/adf-schema) of
	/// the format.
	#[beet::test]
	fn reads_items_and_titles() {
		let text = |text: &str| json!({ "type": "text", "text": text });
		let words = json!([
			text("Ask "),
			{ "type": "mention", "attrs": { "id": "1", "text": "@Wren" } },
		]);
		let holds = |kind: &str, content: &Json| {
			json!({ "type": kind, "content": content })
		};
		let spade = holds("paragraph", &json!([text("A spade")]));
		AtlassianDocument::read(&json!({ "type": "doc", "version": 1, "content": [
			holds("taskList", &json!([holds("taskItem", &words)])),
			holds("decisionList", &json!([holds("decisionItem", &words)])),
			holds("mediaSingle", &json!([holds("caption", &words)])),
			{ "type": "expand", "attrs": { "title": "Tools" }, "content": [
				{ "type": "nestedExpand", "attrs": { "title": "Shed" }, "content": [spade] },
			]},
		]}))
		.xpect_eq(
			"Ask @Wren\n\nAsk @Wren\n\nAsk @Wren\n\nTools\nShed\nA spade",
		);
	}
}
