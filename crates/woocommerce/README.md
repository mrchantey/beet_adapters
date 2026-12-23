# beet_adapters_woocommerce

The products, orders, payments and customers of a shop that runs WooCommerce: what it sells through the `catalog/` verbs, what was bought through `orders/`, what was paid and refunds through `payments/`, and its customers through `contacts/`. An independent project, neither made nor endorsed by WooCommerce or Automattic.

State: `mocked`. Every verb is tested against a mock written from the published reference of WooCommerce's REST API and from its published source. None has been run against a real shop.

```bsx
<WooCommerceAccount bx:ref="shop" name="shop" site="https://shop.example.com" key="ck_your_consumer_key" secret="SHOP_WOOCOMMERCE"/>
<WooCommerce account=$entity:shop verbs=["catalog", "orders", "payments"] watch=["orders"]/>
```

## Setup

1. The site is served over https, and its permalinks (Settings, Permalinks) are any but Plain. Its API is answered beneath neither.
2. In the shop, under WooCommerce, Settings, Advanced, REST API, [add a key](https://woocommerce.com/document/woocommerce-rest-api/) for a user who may do what the verbs do: a shop manager, or an administrator where customers have custom fields. Choose its permissions by the table below.
3. Name the site and the consumer key, `ck_..`, in `<WooCommerceAccount/>`. Keep the consumer secret, `cs_..`, as the secret the account's `secret` names.
4. `accounts/check shop` reads the shop with it.

### Permissions

A key says neither what it may do nor whose it is, so a check cannot tell either. A call it may not make is refused by name.

| verbs | permissions |
|---|---|
| `catalog/`, `orders/`, `woocommerce/stock`, `payments/{list,get}`, `contacts/{list,get,find}`, every feed | Read |
| `payments/refund`, `contacts/{create,update}`, `changes/{register,unregister}` | Read/Write |

One that may only write cannot be used here, each write reading first.

### Webhooks

Each feed is polled every five minutes and `contacts` every hour, or as `every` says. To hear at once, serve `changes/hook/woocommerce` at a public address and run `changes/register`, which adds a webhook for each of what is created, updated and deleted. Each posts the whole of what changed, a buyer's name and address with it, of which only ids, times and an order's total and status are read.

- What is put in the trash or deleted is told by its webhook and by nothing else, as is a change to one variation of a product.
- A shop turns off a webhook that could not be delivered some times in a row. Run `changes/register` again to turn it on.

## Its own verb

- `woocommerce/stock/<variant>` is how many of a variant there are to sell, those of its whole product where the shop counts them together, below zero where it was oversold and `null` where nobody counts it, beside the status the shop shows. It is `null` for no such variant.

## Terms worth knowing

- The API is each shop's own, so its terms are the shop's, and its limits its host's.
- WooCommerce's name belongs to its owner: see its [trademark guidelines](https://woocommerce.com/trademark-guidelines/) before naming a product by it.

## What it lacks

- `payments/create-link`: a shop is paid at its checkout, whose link is of an order made first.
- A repeated `payments/refund` that is known for one. A refund is a person's alone, and one whose answer was lost is looked for at the gateway, since the shop forgets a refund its gateway did not answer.
- What became of a refund the shop no longer holds. It lets go of one its gateway turned away, as of one a person removed, and does not say which, so its outcome is unknown and the buyer may have the money.
- `contacts/updated`: customers are listed by id, name or the day they registered. The `contacts` feed reads every one of them instead.
- A repeated `contacts/create` that is known for one. An address is one account's alone, so the repeat is refused as taken.
- A customer's display name, which is refused, and one without an email, which every account needs.

## What it does not promise

- An order has one payment, whose id is the order's own. It was made when the order was, whenever it was paid, and one with nothing to pay has none. An order paid by hand says it was paid, and not by whom.
- An order says it was paid whatever mode its gateway was in, so one bought with a test card is told from no other.
- `payments/refund` gives the money back through the gateway the order was paid by, and is refused, with nothing sent, for one that cannot. It restocks nothing. The shop may mail the buyer, as it does for any refund.
- A refund recorded by hand counts as given back, as the shop counts it, and one removed from the shop does not.
- Once a refund sent from here is gone from the shop, no more is sent toward its order for a year, neither the same again nor another, and `payments/refund` says to look at the gateway. What is still owed is given back there.
- An order in the trash is in no list, and is read by its id as canceled.
- `contacts/list` holds those with an account of the role `customer`. Who bought as a guest is on the order alone. `contacts/find` finds an account of any role.
- `contacts/create` makes an account, and the shop may mail its owner.
- Custom fields are a customer's meta data. A shop shows them to an administrator's key alone, writes with any other being refused, and keeps to itself those whose name begins with an underscore. What else the site's plugins keep is shown too.
- A price is as it is set, with or without tax as the shop has it. One finer than its money, and that of a grouped product, is unknown.
- A variation left open to any choice is one variant, named so.

## Where it runs

On native and on wasm. A key pair is for a server: a page should never hold it.

## Examples

- [`catalog.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/woocommerce/examples/catalog.bsx), what is sold and how many of it there are, and what has changed
- [`orders.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/woocommerce/examples/orders.bsx), orders, how each was paid, and refunds as commands
- [`customers.bsx`](https://github.com/mrchantey/beet_adapters/blob/main/crates/woocommerce/examples/customers.bsx), the customers as commands

```sh
just cli --entry=crates/woocommerce/examples/orders.bsx orders/list --since=2026-12-01
```
