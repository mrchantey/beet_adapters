# beet_adapters_surveymonkey

The surveys of a SurveyMonkey account: what each asks and what was answered, through the `forms/` verbs. An independent project, neither made nor endorsed by SurveyMonkey.

State: `mocked`. Every verb is tested against a mock written from [SurveyMonkey's documentation](https://api.surveymonkey.com/v3/docs), and none has been run against a real account.

```bsx
<SurveyMonkeyAccount bx:ref="studio" name="studio" secret="STUDIO_SURVEYMONKEY"/>
<SurveyMonkey account=$entity:studio verbs=["forms"] watch=["form-responses"] forms=["105724755"]/>
```

## Setup

1. On [SurveyMonkey's developer site](https://developer.surveymonkey.com) choose My Apps, then Add a New App, a private one. In its settings allow the scopes of the verbs mounted, and copy its access token.
2. `accounts/login studio` asks for it, and `accounts/check studio` says whose it is.

**A new app is a draft, and SurveyMonkey turns it off after 90 days** unless it is deployed. Deploying one as private needs a paid plan that includes direct API access, which SurveyMonkey lists among its Enterprise features.

| Verbs | Scopes, by the name each has in the app's settings |
|---|---|
| `accounts/check` | View Users |
| `forms/list`, `forms/get` | View Surveys |
| `forms/responses`, `forms/response` | View Surveys and View Response Details |
| `watch=["form-responses"]` | View Response Details |
| `changes/register` | View Webhooks and Create/Modify Webhooks |

**A Basic account reads the answers of no more than 25 responses of each survey**, and is refused past them. A paid one reads them all.

An account kept in the EU or in Canada names where, `host="api.eu.surveymonkey.com"` or `host="api.surveymonkey.ca"`.

## Forms

A form is a survey, its id the number `forms/list` gives.

- A question that asks for several things is one question for each: `16:1602` is a row of it, `28:2801:2821` a row and a column. A comment beside the choices is a question of its own.
- An answer is told in the words of the choice picked, and a ranking is the rows in order.
- A rating of stars is a number. One whose choices have words is answered with them, and its description says what each counts for.
- A date is `2027-03-01`, one with a time `2027-03-01T14:30` in no zone, and a time `14:30`.
- An uploaded file is given by its address, SurveyMonkey telling no name. The address lapses after about 12 hours.
- A custom variable `member` is kept under `variable:member`.
- **No question is said to be `required`**, since a survey may skip any of them and the API tells of no such logic.

Only finished responses are read, never one partly filled in, over quota or disqualified. When one was `submitted` is when it was begun and the time spent on it, and `--since` also answers a response edited since.

## Changes

`watch=["form-responses"]` polls each of `forms` for what is finished and what is edited, every quarter of an hour or as `every` says. **A new app has 500 calls a day**, and each survey watched takes one each time, so five surveys take nearly all of them.

To hear at once, keep the app's client id and its secret as `<client id>&<secret>` under a name of your own, say so with `hook_secret="STUDIO_SURVEYMONKEY_APP"` on the account, serve `changes/hook/surveymonkey` at a public address and run `changes/register`. It adds one webhook over every survey named, for responses as they are finished. SurveyMonkey allows an address a single event, so an edit is still told by the poll. After naming another survey register again, which changes the webhook there is.

Naming another survey also begins the watch again from then.

## Terms worth knowing

By the [API terms](https://www.surveymonkey.com/developer/tou/):

- An app may not replace what SurveyMonkey itself does, nor help move what it holds to a competitor.
- What the API answers may not train a model. A model may read it to answer you, where it keeps nothing to improve itself by.
- A token is used by the app it was made for alone, and an app is to have a privacy policy.

## What it lacks

- Making or changing a survey, collecting responses, and sending invitations.
- The collector a response came by, who was invited, and a quiz's score.
- Totals and trends, which SurveyMonkey counts itself.

## What it does not promise

- A question's words may hold the HTML its author gave them, and one asked in several wordings has them all.
- A response that was removed is told by no feed.

## Where it runs

On native and on wasm. In a browser it needs a worker or an extension's permission, and a token does not belong in a page.

## Examples

- [`responses.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/surveymonkey/examples/responses.bsx), the surveys and their responses as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/surveymonkey/examples/watch.bsx), what is answered to one survey

```sh
just cli --entry=crates/surveymonkey/examples/responses.bsx accounts/login studio
```
