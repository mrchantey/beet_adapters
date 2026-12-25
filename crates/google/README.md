# beet_adapters_google

Google's products for Beet, sharing one sign in. Each is a feature of its own.

This crate is not Google's, nor endorsed by it. Google's names say what it works with.

| Feature | Product | Contracts | Status |
|---|---|---|---|
| `gmail` | [Gmail](src/gmail/README.md) | `mail` | mocked |
| `google_calendar` | [Google Calendar](src/google_calendar/README.md) | `calendars` | mocked |
| `google_chat` | [Google Chat](src/google_chat/README.md) | `vendor-threads` | mocked |
| `google_contacts` | [Google Contacts](src/google_contacts/README.md) | `contacts` | mocked |
| `google_docs` | [Google Docs](src/google_docs/README.md) | verbs of its own | mocked |
| `google_drive` | [Google Drive](src/google_drive/README.md) | `files` | mocked |
| `google_forms` | [Google Forms](src/google_forms/README.md) | `forms` | mocked |
| `google_groups` | [Google Groups](src/google_groups/README.md) | verbs of its own | mocked |
| `google_meet` | [Google Meet](src/google_meet/README.md) | verbs of its own | mocked |
| `google_photos` | [Google Photos](src/google_photos/README.md) | verbs of its own | mocked |
| `google_sheets` | [Google Sheets](src/google_sheets/README.md) | `table` | mocked |
| `google_slides` | [Google Slides](src/google_slides/README.md) | verbs of its own | mocked |
| `google_tasks` | [Google Tasks](src/google_tasks/README.md) | `tasks` | mocked |
| `google_translate` | [Google Translate](src/google_translate/README.md) | verbs of its own | mocked |
| `youtube` | [YouTube](src/youtube/README.md) | `social` | mocked |

`mocked` means tested against a stand-in written from the vendor's documentation, and never yet against Google.

## Signing in

A `<GoogleAccount/>` signs a person in through an OAuth client you register, since [Google's terms](https://developers.google.com/terms) let no open source project publish one of its own.

1. In the [Google Cloud console](https://console.cloud.google.com/), make a project and enable the api of each product you use, ie the Gmail API.
2. Under *Google Auth Platform*, set up the consent screen and add yourself as a test user.
3. Under *Clients*, create one of the type `Desktop app`. Put its id in the tag, and its secret in the secret the tag's `client_secret` names.
4. Run `accounts/login office`.

```html
<GoogleAccount bx:ref="office" name="office"
	client_id="1234.apps.googleusercontent.com"
	client_secret="OFFICE_GOOGLE_CLIENT" secret="OFFICE_GOOGLE"/>
```

Sign in opens a browser on this machine. On one without, the address it was sent to is pasted back. Google's device sign in allows few scopes and none of Gmail's, so there is no signing in by a code.

A sign in asks for `userinfo.email`, which names the account, and for the scopes of the verbs you mount, each product's README listing them.

## Worth knowing

- While the consent screen's status is `Testing`, a sign in lasts seven days. One unused for six months ends too, and one with a Gmail scope ends when the password changes.
- A client used by you alone, by fewer than a hundred people who click through a warning, or within your own Workspace organization needs no verification by Google. Any other does, and one that reaches mail from a server also a security assessment each year.
- Signing out revokes every scope the person has granted your project, not this account's alone.
- From 1 February 2027 Google's terms have tools driven by an agent use its own MCP servers or its `gwscli`, unless a Workspace administrator certifies the use as internal.

In a browser, `wasm32` builds but does not sign in, a loopback address being a native app's. A server signs in for it.
