# beet_adapters_wordpress

The posts of a WordPress site as articles: a document saved as a draft, published now or at a time, taken back and put in the trash, through the `articles/` verbs. An independent project, neither made nor endorsed by WordPress.

State: `mocked`. Every verb is tested against a mock written from [WordPress's documentation](https://developer.wordpress.org/rest-api/) and the source it publishes, and none has been run against a real site.

```bsx
<WordPressAccount bx:ref="blog" name="blog" secret="BLOG_WORDPRESS" site="https://blog.example.com" user="editor"/>
<WordPress account=$entity:blog verbs=["articles", "articles/save", "articles/publish"]/>
```

## Setup

1. In the site's admin pages, open your own profile and make an [application password](https://developer.wordpress.org/advanced-administration/wordpress/application-passwords/). It is shown once, and is no use for signing in to those pages.
2. Keep it as the secret the account's `secret` names, in the environment or in the entry's secrets document by `secrets/set BLOG_WORDPRESS`. Its spaces may stay.
3. Name the site and your username as `site` and `user`. `accounts/check blog` then says whose it is.

The site needs HTTPS and WordPress 5.7 or later. Its permalinks must be any but `Plain`, since the API is at `/wp-json` only then. Where they carry `/index.php/`, the API is under it, so give `https://blog.example.com/index.php` as `site`. A site or a plugin may turn application passwords off, and a host that drops the `Authorization` header answers that nobody is signed in.

**A password does everything its user may.** WordPress gives one no scopes, so make it as a user of the least role that will do: an `Author` writes and publishes their own posts, a `Contributor` writes drafts, publishes none and uploads no image.

This is the API every WordPress site has of its own. One hosted at WordPress.com is reached the same way where its plan lets it make application passwords, and not by a WordPress.com sign-in.

## Articles

An article is a post, found again by its slug.

- `articles/save` makes a draft, or updates the post already at that slug, and refuses one its readers can see. `articles/save-live` updates that too.
- **Its slug is one WordPress keeps**: lowercase, with no accent, and not digits alone. Any other is refused before anything is sent, and so is one another post has, since WordPress would write its own in its place.
- Its body is kept as one [HTML block](https://developer.wordpress.org/block-editor/reference-guides/core-blocks/), so it reads as it was written. Whoever edits it in WordPress sees HTML, which the editor turns to blocks when asked.
- Its description is the excerpt, and its cover the featured image. Saving without one clears it.
- Tags, categories and the author are left as they are.

WordPress can save a post and not keep all of it, without a word: a cover no longer in its library is passed over, and a pending post saved by one who may not publish loses its slug. Such a save is an error that says so, the post being written all the same.

A post pending review is `Unpublished`. A private one, which its site's editors read, is `Unknown`, so of the two saves only `save-live` changes it, and `articles/publish` shows it to everyone.

`articles/publish` shows a post now, or at the time given. One that was out before keeps its old date, as WordPress does. One already out is given no time, which would take it from its readers until then.

`articles/remove` puts a post in the trash, where WordPress keeps it for thirty days unless told otherwise. A site with no trash refuses, and nothing here removes a post for good.

## Changes

`watch=["articles"]` polls every five minutes, or as `every` says, for each post its user may edit. One put in the trash is a change, and reads as `null` after it. WordPress tells nobody of a change by itself, so there is no hook.

## What it lacks

- A site with plain permalinks, whose API is at `?rest_route=`.
- Pages, comments and custom post types.
- WordPress.com's own sign-in, which needs an app's secret.

## What it does not promise

- An `articles/save` whose reply was lost says its outcome is unknown and is never sent again, WordPress honoring no key for one.
- A user without the `unfiltered_html` capability, which a site gives its administrators and editors and a network of sites only its super administrators, has markup outside a short list dropped from what they save, and nothing says so.
- Text in square brackets that names a shortcode of the site's is run as one.
- A post deleted for good, or made by an import under a day long past, is told of by no feed.
- A scheduled post going out leaves its [modified time](https://developer.wordpress.org/reference/functions/wp_publish_post/) as it was, so no feed tells of that either.
- Plugins change what each of these does. One that publishes elsewhere, or mails subscribers, does so when `articles/publish` is called.

WordPress publishes no limit on requests, though a host may have one.

## Where it runs

On native and on wasm, a browser's page included, since a WordPress site answers [any origin](https://developer.wordpress.org/reference/functions/rest_send_cors_headers/) unless a plugin has it otherwise. A password does not belong in a page others load.

## Examples

- [`articles.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/wordpress/examples/articles.bsx), the posts of a site as commands, and what has changed

```sh
just cli --entry=crates/wordpress/examples/articles.bsx articles/list
```
