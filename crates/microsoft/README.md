# beet_adapters_microsoft

Microsoft's products for Beet, sharing one sign in. Each is a feature of its own.

This crate is not Microsoft's, nor endorsed by it. Microsoft's names say what it works with.

| Feature | Product | Contracts | Status |
|---|---|---|---|
| `excel` | [Excel](src/excel/README.md) | `table` | mocked |
| `microsoft_teams` | [Microsoft Teams](src/microsoft_teams/README.md) | `vendor-threads` | mocked |
| `onedrive` | [OneDrive](src/onedrive/README.md) | `files` | mocked |
| `outlook` | [Outlook](src/outlook/README.md) | `mail` | mocked |
| `outlook_calendar` | [Outlook Calendar](src/outlook_calendar/README.md) | `calendars` | mocked |

`mocked` means tested against a stand-in written from the vendor's documentation, and never yet against Microsoft.

## Signing in

A `<MicrosoftAccount/>` signs a person in through an app you register, for an account of an organization or a personal one, ie of `outlook.com`.

1. In the [Microsoft Entra admin center](https://entra.microsoft.com/), under *App registrations*, make a new registration. *Supported account types* says who may sign in: for a personal account choose one that includes them.
2. Under *Authentication*, add the platform *Mobile and desktop applications* with the redirect `http://localhost`. To sign in by a code typed on another device, also turn on *Allow public client flows*.
3. Under *API permissions*, add the delegated permissions of Microsoft Graph that each product's README lists.
4. Put the *Application (client) ID* in the tag, and run `accounts/login office`.

```html
<MicrosoftAccount bx:ref="office" name="office"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	secret="OFFICE_MICROSOFT"/>
```

An app registered for one organization alone names it, `tenant="contoso.example"`. One for personal accounts alone says `tenant="consumers"`. One under the platform *Web* has a secret, named by `client_secret`, and one under *Mobile and desktop applications* must not send any.

Sign in opens a browser on this machine. On one without, a code is typed on another device, or the address the browser was sent to is pasted back.

A sign in asks for `User.Read`, which names the account, for `offline_access`, which lets it last, and for the scopes of the verbs you mount. `scopes=["ChannelMessage.Read.All"]` asks for more, ie those an administrator must consent to, and `scopes=["Files.ReadWrite"]` has Teams send and read files that are no pictures.

## Worth knowing

- An organization decides what its people may consent to, and may ask an administrator to approve an app before anyone in it can sign in.
- A sign in unused for ninety days ends. Some last far less, ie [12 hours or 24](https://learn.microsoft.com/en-us/entra/identity-platform/refresh-tokens#token-lifetime) for an account federated by SAML or signed in by an emailed passcode.
- Microsoft has no way for an app to end its own consent. Signing out forgets the session here, and a member of an organization ends the consent itself at [My Apps](https://myapps.microsoft.com).
- [Its terms](https://learn.microsoft.com/en-us/legal/microsoft-apis/terms-of-use) ask that an app take no more permission than it needs, so mount the verbs you use.
- The clouds of the US government and of China have addresses of their own, which are not reached.

In a browser, `wasm32` builds but does not sign in, a loopback address being a native app's. A server signs in for it.
