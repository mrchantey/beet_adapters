# beet_adapters_typeform

The forms of a Typeform account: what each asks and what was answered, through the `forms/` verbs. An independent project, neither made nor endorsed by Typeform.

State: `mocked`. Every verb is tested against a mock written from [Typeform's documentation](https://www.typeform.com/developers/), and none has been run against a real account.

```bsx
<TypeformAccount bx:ref="studio" name="studio" secret="STUDIO_TYPEFORM"/>
<Typeform account=$entity:studio verbs=["forms"] watch=["form-responses"] forms=["u6nXL7"]/>
```

## Setup

1. In Typeform's account settings choose Personal tokens, then Generate a new token, with the scopes of the verbs mounted. It is shown once.
2. `accounts/login studio` asks for it, and `accounts/check studio` says whose it is.

The free plan includes the API, and collects ten responses a month.

| Verbs | Scopes |
|---|---|
| `accounts/check` | `accounts:read` |
| `forms/list`, `forms/get` | `forms:read` |
| `forms/responses`, `forms/response`, `watch=["form-responses"]` | `forms:read` and `responses:read` |
| `changes/register` | `forms:read` and `webhooks:write` |

An Enterprise account that keeps its responses in the EU names where, `host="api.eu.typeform.com"` or `host="api.typeform.eu"`. Typeform answers at any other address that a form has no responses, so the form's own record of where they are is read first, and before a webhook is added, and one kept elsewhere is an error saying where.

## Forms

A form's id is the part of its address after `/to/`. Each question is by its own id, those of a group in the group's place and each row of a matrix a question of its own.

- A question is `required` only where every response comes to it. One after a logic jump may have been passed over, so it is not, and nor is one whose words recall a hidden field or the answer to a question that is not required, since Typeform hides it until there is something to recall.
- A hidden field, ie `https://example.typeform.com/to/u6nXL7#member=19`, is kept under `hidden:member`.
- A date is a day, however the form writes one.
- An uploaded file and a signature are each a file, by an address that only the account's token opens. Its name is not told, since Typeform says not to read one from the address.
- A payment and a recorded answer are Typeform's own values, a recording's with its transcript where there is one.

Only finished responses are read, never one partly filled in.

## Changes

`watch=["form-responses"]` polls each of `forms` every five minutes, or as `every` says. **Typeform may take half an hour to list a response**, so each is asked for again until an hour has passed, and lands once.

To hear at once, serve `changes/hook/typeform` at a public `https` address and run `changes/register`, which gives each form a webhook of its own. The pricing page lists webhooks from the Basic plan up. Typeform ends one whose address answers `404`, and registering again brings it back.

Naming another form begins the watch again from then.

## Terms worth knowing

- By the [developer terms](https://www.typeform.com/legal/developer-terms-and-conditions) whoever uses the API warrants that they are no direct competitor of Typeform's.
- A token is its user's own, and never shared.

An account is allowed two requests a second between all its tools, which the adapter keeps to for its own.

## What it lacks

- Responses edited after they were submitted, there being none.
- Making or changing a form. Typeform's own call replaces the whole form, and deletes what was answered to any question left out.
- A form's score, its variables, and the browser and referrer of whoever answered.

## What it does not promise

- A question changed since from one choice to several has the older answers as text and the newer as lists.
- `{{field:..}}` in a question's title, where the form recalls an earlier answer, is left as Typeform writes it.
- A response deleted at Typeform is told of by no feed.

## Where it runs

On native and on wasm. Typeform documents no answer to another site's page, so in a browser it needs a worker or an extension's permission, and a token does not belong in a page.

## Examples

- [`responses.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/typeform/examples/responses.bsx), the forms and their responses as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/typeform/examples/watch.bsx), what is submitted to one form

```sh
just cli --entry=crates/typeform/examples/responses.bsx accounts/login studio
```
