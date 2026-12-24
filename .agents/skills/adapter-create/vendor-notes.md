# What to write down of a vendor

For the notes of step 1, and for the second reading of step 10. Each answer has the address of the page that gives it, and one that no page gives is written down as not settled. In italics is what went wrong in an adapter whose author had not asked.

## The account

- How it signs in, what must be registered first and by whom, and whether a new customer may still register it. *An adapter was built on a sign in closed to new apps.*
- Where each part of a token request goes: address, form, header. How long a token, a session and an unused session last, and what a refused refresh answers.
- What a key reaches, and whether it names an account.
- Every limit, not the first one found: by the second, the minute, the day, at once, by key and by account, and those of single calls. What a throttle's status, code and headers are, and how long it lasts where no header says. *A minute's limit was kept and a second's was not. One listing cost more than a whole minute allows, so a feed never got past it.*
- The version, how it is pinned, and what is deprecated.
- What its terms say of keeping data, of automation and of its name.

## Each request

- Address and method, the headers required, and whether the body is JSON or a form.
- Its scopes, each set that is enough alone, and those of any read made on the way. *A send was refused after it had gone, for want of the scope to read it back.*
- Every parameter: its type, whether it is required, its longest and largest, the words it takes. *A document was refused for a tax code nobody sent.*
- **The default of every parameter not sent.** *Removed items were listed. Only the user's own were. A price was worked out again at another rate. Guests were mailed by a call said to tell nobody.*
- What a value out of range does: refused, moved, or dropped in silence. *A meeting asked for in the past was made for now.*
- Who is told by it, by mail, text or notice, and how that is stopped. What it costs the account, ie a credit.
- Whether an unset field means unchanged, cleared or the default.
- What sending it twice does, whether it takes a key, how long the key is kept and whether a refusal is kept under it. What part of it can have happened when it fails.

## Each reply

- Every field read: its type, whether it may be absent or null, its unit. An example that has a field does not promise it. *A link was made and reported as failed, its reply lacking an optional field.*
- Every word an enumerated field takes, in the schema and in the guides, whose spellings differ. What each means for the state it is mapped to. *A finished upload read as unfinished, spelled another way.*
- Times: their zone, their precision, and which of them move with which change. *A feed went by a time that an edit did not move.*
- Amounts: whether they are in whole units or hundredths, before or after tax, fees and refunds.
- Ids: whether one item has two forms, and whether an id is unique alone or only within its parent.
- What is cut short, ie a nested list, a long text or a total that lags, and how the rest is read.

## Each listing

- Its order, whether that is promised, and what it leaves out unless asked.
- How the last page is told, whether a page may be short or empty with more to come, and the largest page.
- How long a cursor lives, and what a lapsed one answers.
- Whether a filter by time holds its first and last instant, and by which time it goes.

## Each refusal

- Its status, code and body, one row for each code that any call used may answer. *An id nobody has read as a refused key, a closed account as one too, and a day's quota as a moment's, which was tried again.*
- Which refusals mean that nothing happened, and which that it may have, or that it will later, ie an act held for approval.
- A `200` holding a failure, whole or in part.

## Changes and webhooks

- What tells of a change: a cursor, a filter by time, a webhook. What each of them leaves out, removals above all.
- How a webhook is added, by a call or by hand, in which region or for which owner, and with which scope. What adding one does to those already there. *Registering took down another's address.*
- How a delivery is signed: the header, the algorithm, the encoding, exactly which bytes, and whether a time is signed.
- Every kind of delivery and its body, that of a removal and of a test too. *The delivery of a removal held only an id, did not parse, and was lost.*
- How often one is sent again, what answer it wants, and when the vendor turns a webhook off. When it lapses.
