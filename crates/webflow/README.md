# beet_adapters_webflow

One Webflow site: its articles, the items of a collection, through the `articles/` verbs, its forms and what was submitted to them, through the `forms/` verbs, and what has changed in either. An independent project, neither made nor endorsed by Webflow.

State: `mocked`. Every verb is tested against a mock written from [Webflow's published reference](https://developers.webflow.com/data/reference), and none has been run against a real site.

```bsx
<WebflowAccount bx:ref="studio" name="studio" secret="STUDIO_WEBFLOW"/>
<Webflow account=$entity:studio collection="Blog Posts" verbs=["articles", "articles/save", "forms"] watch=["form-responses"]/>
```

## Setup

1. In the site's settings, under `Apps & integrations` then `API access`, an administrator makes a [site token](https://developers.webflow.com/data/reference/authentication/site-token). It is shown once.
2. Give it the scopes your verbs use.
3. `accounts/login studio` asks for it.

| To | Scopes |
|---|---|
| read or watch articles | `sites:read`, `cms:read` |
| save, publish, unpublish and remove them | those, and `cms:write` |
| read one form | `forms:read` |
| list forms, or read or watch responses | the same, and `sites:read` |
| give an article a cover from code | `assets:write` beside those of an article |
| register webhooks | `sites:write` beside those of what is watched |

A token reaches the one site it was made in, so `tenant` may be left out. It lapses after a year in which nothing uses it.

## Articles

An article is an item of one collection, found again by its slug. `collection` names it, by name, slug or id, and may be left out where the site has one alone.

| Of an article | Goes in |
|---|---|
| title and slug | the item's name and slug |
| body | the collection's rich text field |
| description | its plain text field |
| cover | its image field |

Where a collection has several fields of a kind, name one as `body`, `summary` or `cover`. A description or a cover there is no one field for is refused, and so is any body. Saving without a description or a cover clears its field, and every other field is left as it is. One the collection requires must be filled in Webflow first, or it refuses the article.

- `articles/save` makes a draft, or updates the one at that slug, and refuses one its readers can see. `articles/save-live` updates that where they see it.
- `articles/publish` puts an article on the live site at once, with no publish of the whole site. Webflow refuses where the site's domains were last published at different times.
- `articles/unpublish` takes it down and keeps it as a draft.
- `articles/remove` takes it down and deletes it. Webflow keeps none it deletes.
- **A slug is lowercase letters, digits, `-` and `_`.** Any other is refused before anything is sent, and so is one another article has.
- **A body with a code block, a `<pre>`, is refused**, since Webflow empties a body that holds one.

One waiting for the site to be published is `Unknown("queued")`, and an archived one `Unknown("archived")`, so only `save-live` changes either. An article whose changes are held back in a draft is `Published`, and `save-live` or `articles/publish` sends all of its fields out.

## Forms

A question is known by its field's id, and an answer by the name its field has now. An answer whose field was renamed or removed since is kept under the name it was given. A number that does not read as one is left as text.

A form in a component is another form for each place the component is used.

## Changes

`watch=["articles"]` polls every five minutes, and `watch=["form-responses"]` every fifteen, or as `every` says. The responses are of the forms whose ids `forms` lists, or of all of them. **Webflow lists submissions in no order it tells and filters them by no time**, so each poll reads every one, a hundred to a call: a site with many should be told instead.

To be told at once, serve `changes/hook/webflow` at a public `https` address and run `changes/register`. It adds a webhook for each kind of event watched and keeps the key Webflow signs each by. Webflow deactivates a webhook whose address keeps failing and says so by email: `changes/register` again begins anew. Two servers that share a secret store share those keys, so only the last to register is believed.

Only a webhook tells of an article removed.

## What it lacks

- Publishing at a time, which Webflow allows only in its editor.
- Any locale but the site's primary one.
- Whether a question must be answered, and whether a response was edited.

## What it does not promise

- An `articles/save` whose reply was lost says its outcome is unknown and is never sent again, Webflow honoring no key for one.
- That an article's address is a page. It is the collection's template page at the first of the site's own domains that is published, else at `webflow.io`.
- That a poll sees an article published or taken down and not otherwise changed, which Webflow does not say it counts as an update. A webhook does.

Webflow allows a key 60 requests a minute on its lesser plans, so calls are spaced to that.

## Where it runs

On native and on wasm.

## Examples

- [`articles.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/webflow/examples/articles.bsx), the posts of a site as commands, and what has changed
- [`enquiries.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/webflow/examples/enquiries.bsx), what a site's forms ask, and what was submitted

```sh
just cli --entry=crates/webflow/examples/articles.bsx accounts/login studio
```
