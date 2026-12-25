# Google Groups

Who is in the groups of an organization, and somebody added, given another role or taken out. No contract is about that, so its verbs are its own. Status: mocked.

```html
<GoogleGroups account=$entity:office
	verbs=["google_groups/groups", "google_groups/members"]/>
```

**For the groups of a Google Workspace or Cloud Identity organization alone.** Google has no api for any other, ie one made with a Gmail account, which is managed on its [web page](https://groups.google.com/).

Enable the *Cloud Identity API* in the project of your OAuth client. The account is a [`<GoogleAccount/>`](../../README.md), and need be no administrator's. An administrator must have turned on *Groups for Business* for the organization.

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
- A group is written to as any address is, by `<Gmail/>`, and what is said in it reaches whoever's `delivery` has it sent to them. Google has no api that reads its conversations.
- What an owner, a manager and a member may each do is the group's own setting. By default a manager may add and remove people, and only an owner may make another. Google refuses what the account may not do.
- `google_groups/groups` leaves out a group whose members the account may not see, and Google does not say that it did.
- Somebody banned from a group is not told of, and cannot be managed here.
- A group may be in another, of the kind `group`. Those in it are not listed again.
- An act answers `is_pending` where Google took it and has not finished, so a read may not show it yet.
- An act already done is a success, so asking again is safe. Adding somebody who is there with another role is refused, naming what they are.
- A role is read before it is changed, so where two change one person's at once the later wins, or is refused.
- Google tells of no changes, so there is nothing to watch.

## Left out

Making, renaming and deleting a group, and who may join, post or see it, which are done on the group's page. When a membership ends by itself is told as `until`, and is not set here, being for the Enterprise editions, as is asking who is in a group through another.

## What is not promised

- Google's pages list neither its refusals nor a quota. A group or a person that is not there is taken to be answered as not found, and this asks at most twice a second.
- They do not say whether somebody added is told of it.
