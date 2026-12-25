# Google Contacts

The contacts a person keeps with Google, on the `contacts` contract. Status: mocked.

```html
<GoogleContacts account=$entity:office
	verbs=["contacts", "contacts/create", "contacts/update"]
	watch=["contacts"]/>
```

Enable the *People API* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md). A contact is named by its id as `contacts/list` has it, ie `c1234567890`.

## Scopes

| Verb | Asks for |
|---|---|
| `contacts/list`, `contacts/updated`, `contacts/get`, `contacts/find`, watching `contacts` | `contacts.readonly`, `contacts` doing as well |
| `contacts/create`, `contacts/update` | `contacts` |

## What is read and written

- A contact has one address, number and company here, the one Google shows first. The others it holds are kept when that one is changed. Clearing it takes out that value alone, so the next shows in its place, unless the entry holds more, ie a job's title beside the company.
- `contacts/find` looks at every address of a contact, so it may answer with one whose first is another, reading again a contact with the hundred addresses a listing stops at. It reads through all the contacts, as Google's own search answers from a cache and stops at thirty.
- `display_name` is given only for a contact with neither a given nor a family name, and is refused on writing, Google making it of the two.
- `custom_fields` are the contact's own labeled fields, and hold text alone. Of two with one label, the first is read and written.
- Birthdays, notes, labels and postal addresses are left as they are and not shown.
- *Other contacts*, which Google adds from whom you write to, are not among them, nor is the directory of a Workspace domain.
- Nothing deletes a contact.

## Watching

`watch=["contacts"]` tells of each contact added, changed or deleted, asking every five minutes. Google may take several minutes more to say so. A contact whose id Google changes, as it ties it to a profile, is told as the old one removed and the new one changed.

Starting to watch reads through all the contacts once, and catching up after the place in the changes has lapsed reads through them twice. Google says that place, a sync token, expires 7 days after the full sync, and does not say whether reading the changes renews it. Where it does not, this happens every week.

## What is not promised

- A contact whose creation was sent and never answered is not sent again: find it by its address first. Google's reference gives a creation no key, and tells of no refusal of a second contact with one address.
- A contact somebody else changed in the meantime is read again and changed once more. If it moved on twice, the change is refused.
- How many requests are allowed is in your project's console, the reference giving no figures. Writes have a daily quota as well, and the first page of a full read for watching has one of its own, which Google will not raise.
