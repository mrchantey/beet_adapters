# Google Forms

What a person's Google forms ask and what was answered, on the `forms` contract. Status: mocked.

```html
<GoogleForms account=$entity:office verbs=["forms"]
	watch=["form-responses"] forms=["1IntakeOfThePottery"]/>
```

Enable the *Google Forms API* in the project of your OAuth client, and the *Google Drive API* too for `forms/list`, which only Drive answers. The account is a [`<GoogleAccount/>`](../../README.md). A form's id is the part of its address between `/d/` and `/edit`, and not the one in the link its responders are sent.

## Scopes

| Verb | Asks for |
|---|---|
| `forms/list` | `drive.metadata.readonly`, whose names of files are all it shows |
| `forms/get` | `forms.body.readonly` |
| `forms/responses`, `forms/response` | `forms.responses.readonly` and `forms.body.readonly`, the questions saying how an answer reads |
| watching `form-responses` | `forms.responses.readonly` |

Leave `forms/list` out, ie `verbs=["forms/get", "forms/responses"]`, and nothing of Drive is asked for.

## Questions and answers

- A row of a grid is a question of its own, named `<the grid>: <the row>`.
- A choice with *Other* is text, since anything may be typed.
- A day is `2027-03-01`, with a time `2027-03-01T14:30:00`, a time `14:30:00` and a duration `PT1H30M`. A day without a year stays `03-01`.
- A file is the id of one in the form owner's Drive, read by [`<GoogleDrive/>`](../google_drive/README.md).
- Where a form collects addresses, the respondent's is under `respondentEmail`.
- A quiz's score is not given.

Only the first page's questions are said to be required. A form may pass over any later page, and Google does not tell of every way it does.

## Watching

A change's item is the form and the response joined by `:`. Each form of `forms` is asked every five minutes. Google tells at once only through a Pub/Sub topic you would run in your own project, which this does without.

A response edited after it was submitted may be told again or not, Google not saying which of the two times it goes by, and one that was deleted is not told.
