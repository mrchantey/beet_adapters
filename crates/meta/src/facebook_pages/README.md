# Facebook Pages

The posts of a Facebook Page on the `social` contract. Status: mocked.

```html
<FacebookPages account=$entity:garden verbs=["social", "social/publish"]/>
```

The Page is the one the account's token is of. The account is a [`<MetaAccount/>`](../../README.md).

## Permissions

| Verb | Needs |
|---|---|
| `social/list`, `social/status` | `pages_show_list`, `pages_read_engagement` |
| `social/publish` | those, and `pages_manage_posts` |

## What a post holds

| | |
|---|---|
| Text | alone, or with any one of the below |
| Link | one, shown as a card |
| Images | JPEG, PNG, GIF, BMP or TIFF of up to 10 MB, private ones too |
| Video | one, with a title if it has one |
| Schedule | from 10 minutes to 30 days ahead |

Removing a post is not offered. Meta's guide shows it, and [its reference](https://developers.facebook.com/docs/graph-api/reference/page-post/#deleting) lets only select developers do it, so remove one in Meta Business Suite.

## What is not promised

- Meta takes no key that makes a call safe to repeat. A post whose answer was lost is reported as unknown, never sent again: look on the Page and among its scheduled posts.
- A video is `Processing` until Facebook has made it ready, which `social/status` tells. It is known by the video's own id, and `social/list` shows it by that of the post holding it.
- A scheduled video is `Scheduled` in the answer that made it. Asked for later it is `Processing`, then `Unknown` until it goes out, Facebook naming no time for it.
- Images prepared and never published are deleted by Facebook within a day.
- A list holds what Meta ranks of the Page's posts, about 600 a year.
- Facebook names no limit to a text, so one too long is refused by Facebook and not before.
- A video is sent whole from memory, in the parts Facebook asks for. The order of those calls is no longer written in Meta's guides, and was put together from its reference.
