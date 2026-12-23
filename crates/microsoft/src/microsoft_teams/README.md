# Microsoft Teams

The chats and channels of whoever a `<MicrosoftAccount/>` signs in, on the `vendor-threads` contract. What is sent is said by that person, Microsoft letting an app say nothing as itself but through a bot of its own.

```html
<MicrosoftAccount bx:ref="office" name="office"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	secret="OFFICE_MICROSOFT"/>
<MicrosoftTeams account=$entity:office
	verbs=["vendor-threads", "vendor-threads/send"] watch=["posts"] {PostArrivals}/>
```

An account of an organization signs in. A personal one has no chats in Microsoft Graph.

## Scopes

| Verb | Scopes |
|---|---|
| `vendor-threads/list` | `Chat.ReadBasic`, `Team.ReadBasic.All`, `Channel.ReadBasic.All` |
| `vendor-threads/history`, watching `posts` | `Chat.Read` |
| `vendor-threads/actors` | `Chat.ReadBasic` |
| `vendor-threads/file` | `Chat.Read` |
| `vendor-threads/send` | `ChatMessage.Send`, `ChannelMessage.Send`, `Chat.ReadBasic` |
| `vendor-threads/edit`, `vendor-threads/delete`, `vendor-threads/mark-read` | `Chat.ReadWrite` |
| `vendor-threads/open` | `Chat.Create`, `Chat.ReadBasic` |

A person may consent to each alone, where their organization lets them. [Microsoft's default consent policy](https://learn.microsoft.com/en-us/entra/identity/enterprise-apps/manage-app-consent-policies) does not for `Chat.Read`, `Chat.ReadWrite` or `Files.ReadWrite.All`, which an administrator then consents to. Reading a channel is another matter: an administrator consents to it, so it is asked for only where the account names it.

```html
<MicrosoftAccount bx:ref="office" name="office"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	secret="OFFICE_MICROSOFT"
	scopes=["ChannelMessage.Read.All"]/>
```

`ChannelMessage.Read.All` reads what is said in a channel, `ChannelMember.Read.All` who is in it, and `ChannelMessage.ReadWrite` edits and deletes there.

A file that is no picture is asked for in the same way. Teams keeps one in OneDrive or SharePoint, and the least scope that puts it there or reads it is `Files.ReadWrite`, the whole of the person's files. Without it such a file is refused, sent or read, before anything is asked of Microsoft, and pictures are sent and read all the same.

```html
<MicrosoftAccount bx:ref="office" name="office"
	client_id="00001111-aaaa-2222-bbbb-3333cccc4444"
	secret="OFFICE_MICROSOFT"
	scopes=["Files.ReadWrite"]/>
```

`Files.ReadWrite.All` also reads one somebody else shared. Sign in again by `accounts/login` after naming either.

## Threads

A chat is a thread, its id the chat's, ie `19:2da4c29f6d7041eca70b638b43d45437@thread.v2`. So is each channel of the teams the person is in, its id the team's and the channel's, and so are the replies beneath a post of one, which the post names in its `thread`.

In a chat `reply_to` quotes the post. In a channel it is said beneath the post, and goes by the ids of both, ie `1616989510408:1616989753153`.

A channel is told by when each post, or anything beneath it, last changed. Each page of its history is in the order it was said, though one page may hold older posts than the next.

## Files

A picture of up to 2.5 MB is sent within the message. Any other file, up to 250 MB and with [`Files.ReadWrite`](#scopes), is kept where Teams itself keeps one: for a chat in the person's OneDrive, under `Microsoft Teams Chat Files` and readable by those in the chat, and for a channel in its team's SharePoint. One is still there should the message not go, and after it is deleted.

## Watching

`watch=["posts"]` tells what is said, edited and deleted in every chat. A channel is watched by naming it, as `vendor-threads/list` has it, with `ChannelMessage.Read.All`:

```html
<MicrosoftTeams account=$entity:office watch=["posts"]
	channels=["<a channel's thread id>"]/>
```

What is said to the person is sent to `changes/posts/microsoft_teams/<account>/<thread id>`: a chat of two, a mention, an answer to their words, and a thread already held. What they say themselves, in Teams or through here, is never answered, nor is another app.

Microsoft [lets an app ask for the same messages no more than once a day](https://learn.microsoft.com/en-us/graph/api/resources/teams-api-overview#polling-requirements), so the feed asks daily and is told of the rest: serve it at a public address and ask `changes/register`, and each delivery has it read what changed. The registration lasts three days and is renewed by itself. Without an address, `changes/poll` asks when you do, and `every="1m"` by the minute, which breaks those terms and can cost the app its access.

## Examples

Each is a scene, run from the repository root with `just cli --entry=crates/microsoft/examples/<name>.bsx`:

| example | what it shows |
| --- | --- |
| `microsoft_teams.bsx` | your chats as cli commands |
| `microsoft_teams_chatbot.bsx` | a conversation per chat, each message a turn of an agent the scene authors |

## Worth knowing

- Teams limits an app to a message a second in a chat, and to listing a person's chats once a second. One it holds off is asked again when it says.
- A text goes as Teams' HTML: bold, italic, strikethrough, code, quotes, links and mentions. A heading, a list or a table is sent as its Markdown is written, and read as Markdown.
- A post is up to 16,000 bytes, well within what Teams delivers once it is HTML.
- A post made only of a card, as an app's often is, reads as an empty one.
- A chat of two is found where there is one already, and otherwise made without telling the other until something is said.

A method with no verb is reached through Microsoft Graph itself.

## What is lacking

- **Showing typing.** Microsoft Graph has no call for it. Only a bot of the Bot Framework shows that it is typing.
- **A send made once.** Microsoft Graph documents no key for one. A send whose answer was lost is never repeated: its outcome is reported unknown.
- **A chat opened with a guest, or with another organization.** `vendor-threads/open` adds both as `owner` and names no tenant, where [Graph asks](https://learn.microsoft.com/en-us/graph/api/chat-post) that a guest of the organization be added as a `guest`, and names the tenant of somebody outside it.
- **How far a channel is read.** Only a chat has it, so `vendor-threads/mark-read` refuses a channel.

## What is not promised

- An edit or a deletion in a chat not spoken in for an hour is not told of, since it does not move the chat in the list the feed reads.
