# Google Photos

The pictures a person picks for this, and pictures and albums of its own added to their library. Google lets no product read the rest of it. No contract is about a library of pictures, so its verbs are its own. Status: mocked.

```html
<GooglePhotos account=$entity:office
	verbs=["google_photos/pick", "google_photos/session",
		"google_photos/picked", "google_photos/picked-file"]/>
```

In the project of your OAuth client enable the *Google Photos Picker API* to pick, which is not the *Google Picker API*, and the *Photos Library API* to upload. The account is a [`<GoogleAccount/>`](../../README.md). Google's pages name no price.

## Verbs

| Verb | Does |
|---|---|
| `google_photos/pick` | begins a session, `{"most": 10}`, and answers the `address` its owner picks at |
| `google_photos/session/:session` | whether they are done, and how long to wait before asking again |
| `google_photos/picked/:session` | what they picked, by its name, size and when it was taken |
| `google_photos/picked-file/:session/:photo` | one of them, whole, or `--within=1024` pixels a side |
| `google_photos/end-session/:session` | ends the session, what was picked being read no longer |
| `google_photos/upload` | adds `{"file": {..}, "description": "Holiday dinner"}` to the library |
| `google_photos/uploads` | what was uploaded here, or what is in one `--album` |
| `google_photos/uploaded-file/:photo` | one of them, as for a picked one |
| `google_photos/albums` | the albums made here |
| `google_photos/create-album` | makes one, `{"title": "Kiln openings"}` |
| `google_photos/add-to-album` | puts what was uploaded in one, `{"album": "..", "photos": [".."]}` |

## Scopes

| Verb | Asks for |
|---|---|
| `google_photos/pick`, `session`, `picked`, `picked-file`, `end-session` | `photospicker.mediaitems.readonly` |
| `google_photos/upload` | `photoslibrary.appendonly` |
| `google_photos/uploads`, `uploaded-file`, `albums` | `photoslibrary.readonly.appcreateddata` |
| `google_photos/create-album`, `add-to-album` | both of the library's, to tell of the album too |

None of them reaches the rest of the library. Google's pages say both that all in an album made here is listed and that only what was made here is, so a picture its owner put in one may be among `uploads --album`.

## Worth knowing

- To pick, open the `address` in a browser signed in to the same account. It cannot be shown within another page, and stops working once they are done. `/autoclose` after it closes the tab for them.
- Ask `google_photos/session` again after `ask_again_seconds`, and give up after `patience_seconds`. A session that expired is answered as forbidden. End each once it is read, Google refusing a new one to whoever has too many.
- A picture comes without where it was taken. A video comes as Google converted it: ask once its state is `ready`, one `processing` or `failed` being refused.
- A session, an album and an upload belong to the OAuth client that made them. Under another `client_id` none is reached.
- An upload is kept as it is and counts towards the owner's storage. Nothing here removes one, or an album: its owner does, in Google Photos.
- `google_photos/uploads` leaves out what its owner archived or deleted.
- Google asks that pictures read from the library be kept no longer than 60 minutes. Their ids may be kept.
- The same bytes uploaded twice are one item. A picture is of 200 MB at most.
- An album is its owner's alone until they share it in Google Photos, which Google does not tell this. So adding to one counts as showing it to others.
- What was asked for under a `token` is done once. Without one, an album whose answer was lost is among `google_photos/albums` where it was made.
- Google's [policy](https://developers.google.com/photos/support/api-policy) has these for storing, editing, printing, exporting and sharing personal pictures. Not for a website's pictures, for a gallery in place of Google Photos, for grouping faces, or for training a model beyond the owner's own.

## Left out

- Reading the whole library, and sharing an album, which Google ended on 31 March 2025.
- Changing a title, a cover or a description, and taking an item out of an album. Each wants a scope more, and its owner does it in Google Photos.
- Text, places and maps in an album, and finding an upload by its date or by what is in it.
- An upload in parts. A file is sent whole, from memory, so one of many gigabytes is not for this.
- Slideshows on a photo frame, which Google keeps for its partners.
- Nothing is watched. Google tells of no change.

## Limits

The library takes 10,000 requests a day for your project, an upload being two, and 75,000 for the bytes. The picker takes 100,000 a minute. A picked file is found by going through what was picked, a request for every hundred. A throttle is waited out for thirty seconds, three times, then answered. No page says how a spent day is told from one, so it is waited out too.
