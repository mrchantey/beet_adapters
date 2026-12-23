# YouTube

The videos of a channel: uploaded, scheduled, listed and removed, on the `social` contract. Status: mocked.

```html
<YouTube account=$entity:garden verbs=["social", "social/publish"]/>
```

Enable the *YouTube Data API v3* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md), and where a person has several channels they pick one as they sign in. By using this you agree to the [YouTube Terms of Service](https://www.youtube.com/t/terms).

## Scopes

| Verb | Asks for |
|---|---|
| `social/list`, `social/status` | `youtube.readonly` |
| `social/publish` | `youtube.upload` and `youtube.readonly` |
| `social/remove` | `youtube` |

## Posts

- A post is a video. YouTube's api makes no other but for projects it has approved, so a text, a link or an image alone is refused before anything is sent.
- The post's text is the video's description, up to 5,000 characters, and its title the video's, up to 100. Without a title the first line of the text is one. Neither may hold a `<` or a `>`.
- Everything but the last piece of a file, 256 KB at most, is uploaded before the post is published. There is no video until that piece arrives, and an answer lost on the way is asked for again, so a video is made once.
- A scheduled video is private until its time.
- A video is `Processing` until YouTube has made it watchable, and one it rejects says why, ie `rejected: copyright`.
- What the package holds of a post, ie its id beside the token it was asked for under, goes within 30 days, as the [Developer Policies](https://developers.google.com/youtube/terms/developer-policies) ask. A token repeated after that posts again.
- Whether a video is made for children is left to your channel's own setting, as is whatever else YouTube asks of an uploader.

## Quota

YouTube gives a project a hundred uploads and 10,000 units a day, over at midnight in California. A page of a listing costs two units, a status one and a removal fifty. A channel has an upload limit of its own too, which a post past it is refused for.
