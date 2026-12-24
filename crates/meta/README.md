# beet_adapters_meta

Meta's products for Beet. Each is a feature of its own.

This crate is not Meta's, nor endorsed by it. Meta's names say what it works with.

| Feature | Product | Contracts | Status |
|---|---|---|---|
| `facebook_pages` | [Facebook Pages](src/facebook_pages/README.md) | `social` | mocked |
| `instagram` | [Instagram](src/instagram/README.md) | `social`, `vendor-threads` | mocked |
| `messenger` | [Messenger](src/messenger/README.md) | `vendor-threads` | mocked |
| `whatsapp` | [WhatsApp](src/whatsapp/README.md) | `vendor-threads` | mocked |

`mocked` means tested against a stand-in written from the vendor's documentation, and never yet against Meta.

## Signing in

A `<MetaAccount/>` holds an access token of an app you make, one account for each Page. The token of [Instagram](src/instagram/README.md#signing-in) and of [WhatsApp](src/whatsapp/README.md#signing-in) is a system user's, and each says how to have one. A Page's own is had this way:

1. In [Meta's app dashboard](https://developers.facebook.com/apps), make an app, and add the use case of each product you use.
2. In the [Graph API Explorer](https://developers.facebook.com/tools/explorer/), choose the app and the permissions the product's README lists, and generate a token as a person who runs the Page.
3. [Make it a long-lived one](https://developers.facebook.com/docs/facebook-login/guides/access-tokens/get-long-lived), and with that ask for `/me/accounts`, whose answer holds a token for each Page. One had this way has no expiration date.
4. Put the Page's token in the secret the tag names, and run `accounts/check garden`.

```html
<MetaAccount bx:ref="garden" name="garden"
	secret="GARDEN_PAGE" app_secret="GARDEN_APP"/>
```

`app_secret` names the secret holding the app's own secret, found in the dashboard under *App settings*. It may be left out. Where it is given, each request is [proven with it](https://developers.facebook.com/docs/graph-api/guides/secure-requests), so the app can be set to refuse a token that was stolen, and it is what Meta's webhooks are checked against. A product that hears by webhook needs `app_id` too, the app's id beside it.

## Worth knowing

- What an app in development mode posts is seen only by people with a role in the app.
- The Page's token ends when the person it was made by changes their password or no longer runs the Page. `accounts/check` says so.
- A version of the Graph API lasts about two years, and this crate asks `v27.0`.
