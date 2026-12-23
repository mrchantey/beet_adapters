# beet_adapters_linkedin

LinkedIn for Beet, the posts of an organization's page or of a person on the `social` contract. Status: mocked.

```html
<LinkedInAccount bx:ref="garden" name="garden" client_id="YOUR_CLIENT_ID" client_secret="LINKEDIN_CLIENT" secret="GARDEN_LINKEDIN"/>
<LinkedInPage account=$entity:garden organization="2414183" verbs=["social", "social/publish"]/>
```

## Set up

1. Create an app in the [LinkedIn developer portal](https://www.linkedin.com/developers/apps) with a verified LinkedIn page. The app is yours: LinkedIn's terms bar asking the people who use a program to register their own, so if you give a runtime to others, register the app they sign in through.
2. On its Products tab, request what the tag needs, as below.
3. On its Auth tab, add the redirect URL `http://localhost:8742/callback`, or another port as `redirect_port`. Copy the client id into the scene, and put the client secret in the environment or the secrets document under the name `client_secret` holds.
4. Run `accounts/login garden` as somebody who administers the page.

LinkedIn's guide asks for an HTTPS redirect URL and its sample program registers one on localhost as above. If the portal refuses it, register any HTTPS page of yours at the same address and sign in with the redirect pasted, as `accounts/login --help` says.

A sign in lasts 60 days. LinkedIn gives a session that renews itself only to apps it approves for one, and any other signs in again when it says so.

## Products

| Tag | Whose posts | Product to request |
|---|---|---|
| `<LinkedInPage/>` | the page numbered `organization`, the number in the address of its admin view | Community Management API, which LinkedIn vets |
| `<LinkedInProfile/>` | the person signed in | Share on LinkedIn, and Sign In with LinkedIn using OpenID Connect, both given at once |

The Community Management API is first granted only to an app that holds no other product, so a page and a profile are two apps and two accounts. Its development tier allows 500 calls a day for the app and 100 for each person signed in.

## Permissions

| Verb | `<LinkedInPage/>` needs | `<LinkedInProfile/>` needs |
|---|---|---|
| `social/list`, `social/status` | `r_organization_social` | not offered |
| `social/publish` | `r_organization_social`, `w_organization_social` | `openid`, `profile`, `w_member_social` |
| `social/remove` | `w_organization_social` | `w_member_social` |

LinkedIn lets no new app read the posts of a person. `social/list` of a profile says so, and `social/status` answers `Unknown`.

## What a post holds

| | |
|---|---|
| Text | up to 3,000 characters, alone or with any one of the below |
| Link | one, shown as a card called by the post's title, or by its address if it has none |
| Images | up to 20 JPEG, PNG or GIF, private ones too |
| Video | one MP4 from 75 KB to 500 MB and 3 seconds to 30 minutes, with a title if it has one |

There is no scheduling: LinkedIn's API publishes a post as it is made.

A `#word` in a text becomes a hashtag. An `@name` stays plain text, as LinkedIn takes a mention only by the id of who is named.

## What is not promised

- LinkedIn's API terms bar automating posts, and limit what may be stored of what is read and for how long. Read them before letting anything publish by itself.
- LinkedIn takes no key that makes a call safe to repeat. A post whose answer was lost is reported as unknown, never sent again: look on the page or the profile.
- It refuses a post that says what a recent one did, which is reported as a duplicate.
- An image or a video prepared and never published stays with LinkedIn, seen by nobody.
- A file of a person's own is posted as soon as it is sent, as LinkedIn does not say when it is ready.
- A listing leaves out the posts made only to be advertisements.
- A video is sent whole from memory.
- Each version of the API is served for a year or so. This asks for `202611`, and `api_version` on the account asks for a later one.
- The 3,000 characters are those of LinkedIn's older API for posts, the newer naming no limit.
