# beet_adapters_stack_exchange

Stack Overflow, or any other site of the Stack Exchange network, as one user of it: searching, reading a question whole, the user's own posts and inbox, and asking, answering and commenting. An independent project, neither made nor endorsed by Stack Exchange.

State: `mocked`. Every verb is tested against a mock written from Stack Exchange's published documentation, and none has been run against a real account.

```bsx
<StackExchangeAccount bx:ref="stack" name="workshop" key="AppRequestKey" secret="WORKSHOP_STACK_EXCHANGE"/>
<StackExchange account=$entity:stack site="stackoverflow" verbs=["stack_exchange"]/>
```

`site` is as the site's address begins, ie `askubuntu`. For another site add another `<StackExchange>` on the same account.

## Setup

1. Register an app on [Stack Apps](https://stackapps.com), and under its Manage OAuth turn on the non-web redirect and the implicit flow. It gives a client id and a request key. The key is no secret and goes in `key`.
2. Let the app in to your account: open `https://stackoverflow.com/oauth/dialog?client_id=<id>&scope=<scopes>&redirect_uri=https://stackoverflow.com/oauth/login_success` in a browser, by the [implicit flow](https://api.stackexchange.com/docs/authentication), with the scopes below parted by commas. The documentation also names `https://www.stackexchange.com/oauth/login_success` to go back to, for whoever has no domain.
3. The token is in the address you are sent to, after `access_token=`. Store it under the name in `secret`.

| verbs | scope |
|---|---|
| `stack_exchange/{search,question,posts}`, `watch=["questions"]` | none that a page names |
| `stack_exchange/inbox`, `watch=["inbox"]` | `read_inbox` |
| `stack_exchange/{ask,answer,comment,accept,remove}` | `write_access` |

A token lapses, as the `expires` beside it says, and nothing renews it: open the address again and store the new one. One with the scope `no_expiry` lasts, which Stack Exchange advises against unless an app truly needs it, as one that polls does.

To write, an app must also have [a post about it](https://api.stackexchange.com/docs/write) on Stack Apps.

## Its verbs

- `stack_exchange/search --text=.. --tag=..` finds questions by words, by any one of several tags, or both.
- `stack_exchange/question/<id>` is a question with its answers and the comments on them all, in markdown.
- `stack_exchange/posts` lists the user's own questions and answers on the site.
- `stack_exchange/inbox` lists what the user was told of on every site, and with `--unread` what is unread. No page read says whether listing it marks it read.
- `stack_exchange/ask`, `stack_exchange/answer/<question>` and `stack_exchange/comment/<post>` publish under the user's name.
- `stack_exchange/accept/<answer>` takes an answer to the user's own question.
- `stack_exchange/remove/<kind>/<id>` deletes a `question`, an `answer` or a `comment` of the user's own, which nothing here brings back.

A question and an answer come with their author, their address and the license they are under, by which they may be shown elsewhere, and a comment with its author, its license and the post it is on.

Stack Exchange [punishes](https://api.stackexchange.com/docs/write) comments posted by rule and an app that pesters, so give an agent the verbs that publish only with consent to each.

## Watching

`watch=["questions"]` tells of a question something happened to, for each of `tags`: one tag, ie `rust`, or up to five parted by `;` that a question must all have. `watch=["inbox"]` tells of what comes to the inbox. Both poll every five minutes, or as `every` says, a minute at least. There is no webhook.

## Terms worth knowing

- A user of an app has 10,000 requests a day, and an address asking over 30 a second is [cut off](https://api.stackexchange.com/docs/throttle) for a while. The adapter asks no more than ten a second for each site.
- An answer may ask that its method be left alone for some seconds. A wait of up to a minute is waited out, and a longer one is an error that says when to ask again. Where it was a refusal that asked for the longer one, a call made before then is sent all the same.
- Answers are cached at Stack Exchange, so what was just written may not be read at once.

## What it lacks

- Editing, voting, flagging and undoing an accepted answer.
- Reading with no account.
- The user's own profile, reputation and achievements.
- Being told of what is removed, or of an inbox item that was read before it was polled for.
- Pages that hold still: where something is removed or read while a long listing is, one item can be passed over.

## What it does not promise

- A `request_id` names each act for five minutes, and one sent again is refused, not answered again. An act whose reply was lost is an `OutcomeUnknown` error, and one asked for again with the token it was given is answered from its receipt.
- A site refuses what it takes for low quality, and says why in the error. Where the site itself would show a CAPTCHA, the API only refuses.
- `stack_exchange/question` reads a hundred answers, the most voted for first, and a hundred comments, the oldest first, and `is_partial` says where there are more.
- An answer's address is made as Stack Exchange's own examples have it, since its documentation gives none unless asked by a filter made for it.
- No page read says how the text of a post is taken, how a write is encoded or where the key goes beside a token, whose header holds one of the two. The adapter sends markdown, a form and a parameter.

## Where it runs

On native and on wasm. Stack Exchange compresses every answer, which Beet's native client and a browser both unpack. Whether it lets a page of another site ask with a token is unproven.

## Examples

- [`questions.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/stack_exchange/examples/questions.bsx), searching, reading and answering as commands
- [`watch.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/stack_exchange/examples/watch.bsx), the questions of two tags and the inbox, watched

```sh
just cli --entry=crates/stack_exchange/examples/questions.bsx stack_exchange/search --tag=rust
```
