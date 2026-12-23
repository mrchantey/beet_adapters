# beet_adapters_salesforce

The contacts of a Salesforce org through the `contacts/` verbs, and what changed or went from among them, as one user of it sees them. An independent project, neither made nor endorsed by Salesforce.

State: `mocked`. Every verb is tested against a mock written from [Salesforce's documentation](https://developer.salesforce.com/docs/atlas.en-us.api_rest.meta/api_rest/intro_rest.htm), and none has been run against a real org.

```bsx
<SalesforceAccount bx:ref="salesforce" name="office" domain="your-domain.my.salesforce.com" client_id="YOUR_CONSUMER_KEY" secret="OFFICE_SALESFORCE"/>
<Salesforce account=$entity:salesforce verbs=["contacts"] watch=["contacts"]/>
```

## Setup

The org's own admin registers an app in it once, and each user signs in through that.

1. In Setup, under External Client App Manager, make an external client app with OAuth enabled.
2. Give it the callback url `http://localhost:8742/callback`. It is compared as text, so another port is set as `redirect_port` too.
3. Choose the scopes `Manage user data via APIs (api)` and `Perform requests at any time (refresh_token, offline_access)`, and leave requiring PKCE on.
4. Turn off requiring a secret for the web server flow and for the refresh token flow. Where the org insists on one, store it and name it as `client_secret`.
5. Put its consumer key in the tag, and the org's My Domain, which is the host of its login page. `accounts/login office` then opens that page, and `accounts/check office` says who signed in.

The user needs the `API Enabled` permission, and the org an edition with API access: Enterprise, Unlimited, Performance or Developer, or Professional where it was added.

`api` is the one scope anything here needs, and there is none narrower: what may be read and changed is what the user may in Salesforce itself. A session unused for 30 days ends.

## Contacts

- A contact needs a last name, `family_name`.
- A company is an account, which is a record of its own. `company_name` links the contact to the account of that name, and is refused where there is none or several, so no account is made or guessed at.
- Custom fields are those the org made for itself, by their API names, ie `Languages__c`. A field holding several options is written `one;two`. Salesforce's own fields are refused as custom ones, and a field the user may not see is left out.
- An address is found in either case, and several contacts may hold it. Where a rule of the org's keeps out a second, it is refused as taken.
- A contact deleted is still read by its id, as archived, until the recycle bin is emptied. One that was merged answers as the one it was merged into.

## Changes

`watch=["contacts"]` asks every five minutes, the least Salesforce recommends, or as `every` says, for whoever was added, changed or deleted. Each asks twice, 576 calls of the day's allowance.

What was deleted is told of for 15 days, or until the recycle bin is purged. A feed that was away for longer is refused, and lists everybody again rather than passing over what it missed.

## Terms worth knowing

By its [API terms](https://www.salesforce.com/company/legal/sfdc-api-terms-of-service/), read before relying on this:

- an app that charges a fee needs Salesforce's partner program
- an integration may not substantially stand in for one of Salesforce's own services, nor get around its limits
- a Developer org is for building and testing, not for running a business

A day allows 15,000 calls to a Developer org and 100,000 or more to an Enterprise one, shared by everything that uses the org. A day's worth spent is an error that is not retried, since Salesforce counts the last 24 hours and does not say when there will be room.

## What it lacks

- A display name to write, a contact's being made of its first and last.
- A write told from its repeat by Salesforce, which only a field the org makes for it could do. A repeat under one token is answered from its receipt.
- Webhooks, which need the org to be set up to send them.

## What it does not promise

- A create whose answer is lost is said to have an unknown outcome, and is not sent again.
- What changed is told by the second, so two changes in one second on either side of a poll are told of as one.
- What a refusal at the limit of calls running together says is not documented, so one worded otherwise is taken for the day's.
- Each version of the API is supported for at least three years, this one being `67.0`.

## Where it runs

On native and on wasm. Whether Salesforce answers a browser's page was not established.

## Example

[`contacts.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/salesforce/examples/contacts.bsx), the contacts as commands, and what changed among them.

```sh
just cli --entry=crates/salesforce/examples/contacts.bsx contacts/list
```
