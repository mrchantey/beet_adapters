# Google Translate

Texts and documents in another language, by Google Translate, through the [Cloud Translation API](https://cloud.google.com/translate). No contract is about languages, so its verbs are its own. Status: mocked.

```html
<GoogleTranslate account=$entity:office project="pottery-1234"
	verbs=["google_translate/translate", "google_translate/languages"]/>
```

## Before you sign in

1. Turn on billing for the Google Cloud project your OAuth client is of. Google translates for no project without it.
2. Enable the *Cloud Translation API* in it.
3. Give the project's id as `project`. The account signed in needs the roles *Cloud Translation API User* and *Service Usage Consumer* on it, unless it has a wider one.

The account is a [`<GoogleAccount/>`](../../README.md), and every verb asks for the scope `cloud-translation`.

## Verbs

| Verb | Does | Google charges |
|---|---|---|
| `google_translate/translate` | texts in the language `to`, plain or html | $20 a million characters |
| `google_translate/detect` | the language a text is in, and how sure Google is | the same |
| `google_translate/translate-document` | a pdf, docx, pptx or xlsx in the language `to`, its layout kept | $0.08 a page |
| `google_translate/languages` | the languages there are, named in one with `--named-in=en` | nothing |

The first 500,000 characters of text a month are free, and no document is. A space and a tag count as characters. These are the prices of December 2026, and [Google's page](https://cloud.google.com/products/translate/pricing) has today's.

So those three are labeled `Money`, and an agent asks before each call. To let it translate texts without asking:

```html
<GoogleTranslate account=$entity:office project="pottery-1234"
	verbs=["google_translate/translate"]
	{VerbRules{verbs: {"google_translate/translate": Allow}}}/>
```

Google sets no limit to a day's characters. Set one in the Cloud console, under the quotas of the api, before an agent has it.

## Worth knowing

- Google's [terms](https://docs.cloud.google.com/translate/attribution) have whoever shows a translation say that it is automatic and from Google Translate, with its badge beside it. `attribution` is there to remind you, and is no badge. A page a search engine reads marks one with `lang="fr-x-mtfrom-en"`.
- Say what language a text is `from` where you know it. Google may fail at a very short one otherwise.
- A text Google failed at has a `text` of `null`, the others beside it being good.
- A blank text comes back as it is, and Google is not asked.
- In html, whatever is within `<span translate="no">` is left as it is. Other markup, ie XML, is not understood.
- What you send is held only while it is translated, by Google's [data usage page](https://docs.cloud.google.com/translate/data-usage), and may be handled in any country.
- A document whose answer was lost says so and is not asked for again, since Google may have charged for it.
- A scanned pdf is translated to 20 pages. `text_pages_only` takes one of up to 300, and leaves scanned pages as they are.
- A refusal over your project's quota is a wait where it is the minute's, and an error where it is the day's, which begins again at midnight Pacific.

## Left out

Glossaries, custom models and batches, which keep their files in Google's Cloud Storage, choosing another model, writing a language in Latin letters, doc, ppt and xls files, which Google's guide takes and its reference does not, and keeping the work within the EU or the US.

## Limits

A request holds 30,000 characters in 1,024 texts, and Google recommends 5,000. A document has 20 MB. Google allows a project 6,000 requests, 6,000,000 characters and 2,400 pages a minute. This asks 300 times a minute at most, half of what listing the languages has.
