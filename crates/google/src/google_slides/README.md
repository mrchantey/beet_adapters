# Google Slides

What is on the slides of a person's Google presentations, read and written as Markdown, by routes of its own. Status: mocked.

```html
<GoogleSlides account=$entity:office
	verbs=["google_slides/list", "google_slides/read", "google_slides/create"]/>
```

Enable the *Google Slides API* in the project of your OAuth client, and the *Google Drive API* too for `google_slides/list` and `google_slides/copy`, which only Drive answers. The account is a [`<GoogleAccount/>`](../../README.md). A presentation's id is the part of its address between `/d/` and `/edit`.

## Verbs

| Verb | Does |
|---|---|
| `google_slides/list` | lists presentations, those last changed first. `--title=Spr` keeps those whose title Google matches to it, by the beginning and never the middle of a word |
| `google_slides/read/<presentation>` | gives its title, its revision, the names of its layouts, and each slide: its id, title, text, notes to the speaker, and whether it is skipped. `--slide` reads one |
| `google_slides/picture/<presentation>/<slide>` | gives a PNG of a slide as it looks, 800 pixels wide, or 200 or 1600 by `--size=small` or `large` |
| `google_slides/create` | makes a presentation of a `title` and the `slides` given, or of what Google begins one with, in the root folder of the account's Drive |
| `google_slides/copy/<presentation>` | copies one, its comments left out, under a `--title`, into the folder it is in where the account can find that. Whoever shares the folder sees the copy, and what is then written in it |
| `google_slides/add/<presentation>` | puts slides in at the end, or `after` one |
| `google_slides/replace/<presentation>` | changes words where they stand, in the format they have, on every slide or one `slide` |
| `google_slides/notes/<presentation>/<slide>` | writes over what a slide's speaker is told |

`verbs=["google_slides"]` offers the three that read. Each that writes is offered where it is named.

To make slides, give each a `title`, a `document` or both, and what its speaker is told as `notes`:

```json
{"title": "Spring firing", "slides": [
	{"title": "What we made", "document": "- 12 cups\n- 3 bowls", "notes": "Pass the blue one around"},
	{"title": "What sold", "document": "| Cup | Sold |\n|---|---|\n| Blue | 7 |"},
	{"title": "Thank you", "layout": "Title slide"}
]}
```

A slide is made of a layout of the presentation's theme, which decides how it looks. Left out, the layout is *Title and body* where there are words and *Title only* where there are none, or in a theme without these the first with a place for just that. `google_slides/read` gives the names there are, and `google_slides/picture` shows what came of it: nothing here moves, sizes or colors anything.

To fill in a template, copy it and replace each of its placeholders:

```json
{"replacements": [
	{"find": "{{name}}", "with": "Robin", "every": true},
	{"find": "{{date}}", "with": "1 March"}
]}
```

`find` is the words as they stand, within one paragraph and without Markdown's marks. Unless `every` is given they must be in one place alone, so a change never lands where it was not meant. Where one is not to be found, none is made. Two that run into one another, one taking words of the other, are refused. Words of a layout, which show on each slide made of it, are neither found nor changed, and nor are the notes looked through.

## Text

| On the slide | As Markdown |
|---|---|
| the first title with any words | the slide's `title`, a line broken in it as a space, and not of its text |
| each other shape with words, one in a group too | paragraphs, in the order Google gives them, which need not be the order they are seen in |
| a list | a list, numbered where it counts |
| words in a monospaced font | code, a paragraph all of them being a block of it |
| bold, italic, struck, raised, lowered, a link | the same |
| a table | a table, its first row the header, a cell that spans several having its words in the first of them, and a list in one as lines |
| word art | what it says |
| a picture, a video, a chart | `[picture: its alt text]` |

A line, a shape without words, the slide's number and a link to another slide are left out of what is read. A link that is no whole address is left out of what is written, and its words are not.

What is written is read from Markdown, or from any `media_type` Beet reads. A slide holds words or one table, and a table beside words is refused, as are a picture and a line across the slide. Some of it is written as the nearest there is: a heading in bold, a quote in italics, a task as `☐` or `☑`, and code in Courier New.

## Scopes

| Verb | Asks for |
|---|---|
| `google_slides/list` | `drive.metadata.readonly`, whose names of files are all it shows |
| `google_slides/read`, `google_slides/picture` | `presentations.readonly` |
| `google_slides/create`, `google_slides/add`, `google_slides/replace`, `google_slides/notes` | `presentations` |
| `google_slides/copy` | `drive.file`, no scope of the Slides API copying |

`drive.file` reaches only the presentations your client made or was handed. To copy one a person merely names, grant the account `drive`.

## What is not promised

- A write goes by the presentation as it was just read, and Google refuses it where a person changed that meanwhile. It is then read again and written anew, twice more at the most. Give the `revision` that `google_slides/read` answered, good for a day, to be refused instead.
- Slides that are added have ids chosen here, so one asked for again with its `token` is never made twice, and a lost reply is made up for by looking for them. Where even that fails, the error names the slide to look for. Notes are the same however often they are written. A presentation made or copied, and words replaced, whose reply was lost are never sent again and say that the outcome is unknown: look for the presentation, or read it.
- The notes of a slide are written once it is there, by a second request. Where that fails the error says so and names the slides, for `google_slides/notes` to write them.
- More words than a layout has room for run over it, and where a table is put, and how large, is Google's to decide: look at a picture of the slide.
- That Google changes words in the format they have, that a line break in the `with` of a replacement begins a paragraph, and that the words of a slide do not take after a list its theme may have are assumed.
- That a new theme's layouts are named as the documentation names the predefined ones is assumed. Where they are not, the first that fits is taken.
- A line broken within a paragraph is taken to be the character `U+000B`, and a list to be numbered where what it shows is a letter or a number with something after it, the documentation not saying.
- Whoever has the address of a picture reaches it as the account does, for half an hour, so it is read here and its address told to nobody.
- Google allows a person 600 reads, 60 writes and 60 pictures a minute, and everybody signed in to one project 3,000, 600 and 300 together. Every write here is a read too.
- Comments are neither read nor written.
- A change is not told. Google tells one of the file alone, which is [Google Drive's](../google_drive/README.md) to watch.
