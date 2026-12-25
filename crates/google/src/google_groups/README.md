# Google Groups

Who is in the groups of an organization, and somebody added, given another role or taken out. No contract is about that, so its verbs are its own. Status: mocked.

```html
<GoogleGroups account=$entity:office
	verbs=["google_groups/groups", "google_groups/members"]/>
```

**For the groups of a Google Workspace or Cloud Identity organization alone.** The Cloud Identity API works with Google Groups for Business only. Any other group, ie one made with a Gmail account, is managed on its [web page](https://groups.google.com/).

Enable the *Cloud Identity API* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md), and need be no administrator's. An administrator must have turned on *Groups for Business* for the organization, and [allow its users to create groups](https://docs.cloud.google.com/identity/docs/how-to/setup).

## Verbs

`:group` is a group's address or its id, and `:member` an address.

| Verb | Does |
|---|---|
| `google_groups/groups` | the groups the account's person is in and their part in each, or those of another `--member` |
| `google_groups/group/:group` | one group: its name, addresses, what it is for and its organization's id |
| `google_groups/members/:group` | who is in it, the role of each, and how its mail reaches them |
| `google_groups/search` | the organization's groups, those with `--name` in their name or `--address` in their address |
| `google_groups/add-member/:group/:member` | puts somebody in it, or another group, as a member or the `--role` given |
| `google_groups/set-role/:group/:member` | makes somebody in it `--role=member`, `manager` or `owner` |
| `google_groups/remove-member/:group/:member` | takes them out of it |

`google_groups/search` needs the organization's id, `<GoogleGroups customer="C046psxkn"/>`, which `google_groups/group` tells of any group.

## Scopes

| Verb | Asks for |
|---|---|
| `add-member`, `set-role`, `remove-member` | `cloud-identity.groups` |
| every other | `cloud-identity.groups.readonly`, which the one above does for too |

## Worth knowing

- **Being in a group is more than its mail.** Whatever is shared with a group is open to everybody in it, so each act is one others see.
- A group is written to as any address is, by `<Gmail/>`, and what is said in it reaches whoever's `delivery` has it sent to them. The Cloud Identity API reads none of its conversations.
- What an owner, a manager and a member may each do is the group's own setting. By default a manager may add and remove people, and only an owner may make somebody an owner or change one. In a locked group only certain administrators may change who is in it. Google refuses what the account may not do.
- `google_groups/groups` leaves out a group whose members the account may not see, and Google does not say that it did.
- Somebody banned from a group is not told of, and cannot be managed here.
- A group may be in another, of the kind `group`. Those in it are not listed again.
- An act answers `is_pending` where Google took it and has not finished, so a read may not show it yet.
- An act already done is a success, so asking again is safe. Adding somebody who is there with another role is refused, naming what they are.
- A role is read before it is changed, so where two change one person's at once the later wins, or is refused.
- The Cloud Identity API tells of no changes, so there is nothing to watch here. An administrator can [watch the audit log](https://developers.google.com/workspace/admin/reports/reference/rest/v1/activities/watch) of the organization's groups, by another api and scope, which this does not use.

## Left out

Making, renaming and deleting a group, and who may join, post or see it, which are done on the group's page. When a membership ends by itself is told as `until`, and is not set here. Google offers both [expiry](https://docs.cloud.google.com/identity/docs/how-to/manage-expirations) and asking who is in a group through another to its Enterprise editions of Workspace and to Cloud Identity Premium alone.

## What is not promised

- No page read lists its refusals or a quota, so this has at most two requests in flight and starts at most 120 a minute.
- A group or a person that is not there is taken to be answered as not found. By [Google's design guide](https://google.aip.dev/193), an account without the permission is answered as forbidden, whether or not it is there.
- Whether somebody added is told of it is on no page read.
