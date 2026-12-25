# Google Docs

What a person's Google documents say, read and written as Markdown, by routes of its own. Status: mocked.

```html
<GoogleDocs account=$entity:office
	verbs=["google_docs/list", "google_docs/read", "google_docs/suggest"]/>
```

Enable the *Google Docs API* in the project of your OAuth client, and the *Google Drive API* too for `google_docs/list` and `google_docs/copy`, which only Drive answers. The account is a [`<GoogleAccount/>`](../../README.md). A document's id is the part of its address between `/d/` and `/edit`. The id in the address of one published to the web is another, and is not found.

## Verbs

| Verb | Does |
|---|---|
| `google_docs/list` | lists documents, those last changed first. `--title=Let` keeps those whose title Google matches to it, by the beginning and never the middle of a word |
| `google_docs/read/<document>` | gives its title, its revision and each tab's text. `--tab` reads one |
| `google_docs/create` | makes a document of a `title` and the text given, in the root folder of the account's Drive |
| `google_docs/copy/<document>` | copies one, its comments left out, under a `--title`, into the folder it is in where the account can find that. Whoever shares the folder sees the copy, and what is then written in it |
| `google_docs/append/<document>` | writes text after everything in a tab, the first where none is named |
| `google_docs/replace/<document>` | changes words where they stand, in the format they have |
| `google_docs/suggest/<document>` | as `replace`, each change a suggestion that somebody then accepts or rejects |
| `google_docs/comments/<document>` | lists its comments, resolved ones among them |
| `google_docs/comment/<document>` | comments `on` some words, or answers a comment as `reply_to`, resolving it with `resolve` |

`verbs=["google_docs"]` offers the three that read. Each that writes is offered where it is named, so an agent can be let suggest and not change.

To fill in a template, copy it and replace each of its placeholders:

```json
{"replacements": [
	{"find": "{{name}}", "with": "Robin", "every": true},
	{"find": "{{date}}", "with": "1 March"}
]}
```

`find` is the words as they stand, within one paragraph and without Markdown's marks. Unless `every` is given they must be in one place alone, so a change never lands where it was not meant. Where one is not to be found, none is made. Words that are part of a change somebody suggested are refused until it is accepted or rejected.

## Text

| In the document | As Markdown |
|---|---|
| a title or a heading | a heading, the title being of the first level |
| a list | a list, numbered where it counts |
| words in a monospaced font | code, a paragraph all of them being a block of it |
| bold, italic, struck, raised, lowered, a link | the same |
| a person, a link to a file | a link |
| a date, a dropdown | what it shows |
| a footnote | `[^1]`, what it says being at the end |
| a table | a table, its first row the header |
| a picture | `[picture: its description]` |
| an equation | `[equation]` |

A suggestion nobody has accepted is left out of what is read, as are headers, footers, a table of contents and a link from one place of a document to another.

What is written is read from Markdown, or from any `media_type` Beet reads, and may hold text and markup alone. Some of it is written as the nearest there is:

- A quote is written as an indented paragraph, a rule as a line under an empty one, a task as `☐` or `☑`, and code in Courier New. Of these only code reads back as what it was.
- A list within another takes the bullets or the numbers of the outermost. One that `append` begins with goes on with a list of the same kind that the document ends in.
- A picture is refused, before anything is written.

## Scopes

| Verb | Asks for |
|---|---|
| `google_docs/list` | `drive.metadata.readonly`, whose names of files are all it shows |
| `google_docs/read`, `google_docs/comments` | `documents.readonly` |
| `google_docs/create`, `google_docs/append`, `google_docs/replace`, `google_docs/suggest`, `google_docs/comment` | `documents` |
| `google_docs/copy` | `drive.file`, no scope of the Docs API copying |

`drive.file` reaches only the documents your client made or was handed. To copy one a person merely names, grant the account `drive`.

## What is not promised

- A write goes by the document as it was just read, and Google refuses it where a person changed that meanwhile. It is then read again and written anew, twice more at the most. Give the `revision` that `google_docs/read` answered, good for a day, to be refused instead.
- Google takes no key with a request. A write whose reply was lost is never sent again and says that its outcome is unknown: read the document. With a `token` it says so each time it is asked again.
- A table and what is in it take two requests. Where the second fails the error says what was written, the table being there with nothing in it.
- Whether Google replaces words in a header, a footnote or a table of contents, or words that are part one format and part another, its documentation does not say. The answer has how many places it counts for each. Where it counts none, that is an error, and what else was asked for is done.
- `google_docs/comments` and every verb that writes read what is suggested in a document, which Google refuses to somebody who may not see it. Whether somebody who may comment and not edit can comment or suggest through the API, its documentation does not say, so Google is left to answer.
- A line broken within a paragraph is taken to be the character `U+000B`, and one in the `with` of a replacement to begin a paragraph, the documentation not saying.
- Google tells of a comment whoever it would of one written in the editor.
- Google allows a person 300 reads and 60 writes a minute, and everybody signed in to one project 3,000 and 600 together. Most writes here are a read too.
- A change is not told. Google tells one of the file alone, which is [Google Drive's](../google_drive/README.md) to watch.
