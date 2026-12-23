# beet_adapters_jotform

The forms of a Jotform account: what each asks and what was answered, through the `forms/` verbs. An independent project, neither made nor endorsed by Jotform.

State: `mocked`. Every verb is tested against a mock written from [Jotform's documentation](https://www.jotform.com/developers/api/), and none has been run against a real account.

```bsx
<JotformAccount bx:ref="studio" name="studio" secret="STUDIO_JOTFORM"/>
<Jotform account=$entity:studio zone="America/New_York" verbs=["forms"] watch=["form-responses"]/>
```

## Setup

1. In Jotform choose My Account, then API, then Create New Key. `Read Access` is enough for everything but `changes/register`, which needs `Full Access`.
2. `accounts/login studio` asks for it, and `accounts/check studio` says whose it is.

An account of another region names it, `host="eu-api.jotform.com"` or `host="hipaa-api.jotform.com"`, and one on an Enterprise server its domain, ie `host="forms.example.com"`.

### The zone

Jotform writes when a form was submitted with nothing of its time zone, so `zone` says it. Its documentation does not tell which it is. Its support has answered that the API gives [Eastern time](https://www.jotform.com/answers/2203548-timezone-for-api-createdat-field) whatever the account is set to, which is `zone="America/New_York"`. **Submit a form and compare `submitted` with your clock before relying on it**, since a wrong zone is no error, only a wrong hour.

## Forms

A form's id is the number its address ends in, and a question's id is Jotform's number for it.

- A question of several parts is one question for each: `3:first` and `3:last` of a name, `7:city` of an address, `19:Cleanliness` of a table's row.
- A date is `2027-03-01`, one with a time `2027-03-01T14:30` in no zone, and a time `14:30`, however the form writes them.
- A question is `required` only where no condition of the form hides a question or skips a page, since Jotform tells of conditions for the whole form.
- An uploaded file is given by its address and its name.
- A signature, a payment, a widget and any other kind there is no word for is Jotform's own value.

`forms/responses --since` also answers a response edited since, whose `submitted` stays when it was first sent.

## Changes

`watch=["form-responses"]` polls every form of the account, or only `forms`, for what is submitted and what is edited. It is one feed, asked every quarter of an hour or as `every` says, at two to four calls each time: what was submitted and what was edited are asked apart, and each that answers is asked again until a page is empty.

**A free account has [a thousand calls a day](https://www.jotform.com/help/406-daily-api-call-limits/)**, which the default leaves more than half of. Asking every five minutes can spend them all.

To hear at once, name `forms`, serve `changes/hook/jotform` at a public address and run `changes/register`, which gives each a webhook. Jotform signs nothing it posts, so a delivery only has the feed ask, and anyone who knows the address can have it ask as well.

Naming another form begins the watch again from then.

## Terms worth knowing

- Jotform's [terms](https://www.jotform.com/terms/) say that its platform may not be accessed "through automated methods" and make no exception for the API that it publishes for that. Ask Jotform before relying on this for anything that matters.

## What it lacks

- Making, changing or submitting a form, and changing what was submitted.
- Whether a response was read, its flag, its notes, and the address it came from.
- Reports, labels and workflows.

## What it does not promise

- A question's words may hold the HTML its author gave them.
- The answers of an encrypted form are what Jotform sends, which is encrypted.
- A response put in the trash is left out, and no feed tells of it.
- In the hour that a clock put back reads twice, a response of the second reading is taken for the first's. The feed looks back over it, and `--since` a time in that hour may leave some out.

## Where it runs

On native and on wasm. In a browser it needs a worker or an extension's permission, and a key does not belong in a page.

## Examples

- [`responses.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/jotform/examples/responses.bsx), the forms and their responses as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/jotform/examples/watch.bsx), what is submitted to any form of the account

```sh
just cli --entry=crates/jotform/examples/responses.bsx accounts/login studio
```
