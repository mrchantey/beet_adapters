# beet_adapters

Adapters connecting Beet to the services an organization already uses

## Context

This repository builds on Beet, which sits beside it at `../beet`. Before working here, read `../beet/AGENTS.md` whole and the descriptions of Beet's skills, `../beet/.agents/skills/*/SKILL.md`, and follow them, and every skill that applies, as if working in Beet, as Beet's own instructions build on the global ones. This file holds only what differs here, and wins where the two conflict.

What differs from Beet's conventions:

- Depend on the `beet` facade, never the individual crates: external `#[action]`/`#[template]` macro expansions emit `beet::` paths, which only resolve against the facade. Direct bevy paths go through `beet::exports::bevy`.
- Tests use `#[beet::test]` and `beet::test_main!()`, the facade re-exports of the beet_core harness; the `test_main!` invocation is `#[cfg(test)]` gated so a plain build does not need the facade's `testing` feature.
- A downstream need alone is no reason to add to beet: upstream only what beet's existing model already wants, saying which concept it extends, in `../beet`, left unstaged there for review.

## Adapters

- Building one, from its vendor's documentation to a merge: `.agents/skills/adapter-create`.
- The root crate is a facade over `crates/*`. A crate is a vendor's where its products share a sign-in (`google`), else the product's own (`discord`), and depends on `beet_adapters_core` for what adapters share, never on the root.
- A crate's directory is its short name, `crates/<name>`, its package `beet_adapters_<name>`, and the root re-exports it as `<name>`.
- A feature is a product, never a company (`gmail`, `google_drive`), under the same name in the root and in the vendor's crate. `default` stays empty, and there is no `all`: that is cargo's `--all-features`.
- Repository, crate and feature names are snake case.
- Every crate takes `beet` from the workspace with no features of its own, so beet compiles once: a library's need joins the workspace set, what only the binary needs the root's `cli` or `deploy`. A crate's dev-dependency adds `testing` and what its example scenes load with.
- Every example is a scene in its crate's `examples/`, loaded by that crate's tests; a route only an example uses lives in the crate's `src/extra`.
- This repository is public: a fixture is invented or taken from a vendor's published examples, and holds no real person, account or token.

### Discord

- The wire types are `twilight-model`'s, imported from it directly. The gateway (`crates/discord/src/gateway.rs`) and the rest client (`client.rs`) are this crate's own, never a twilight client crate, which would bring tokio.

## Commands

- `just cli <args>`: this repo's beet binary, the stock runner plus `AdaptersPlugin` with every feature on, serving `main.bsx`
- `just cli --entry=crates/<name>/examples/<example>.bsx`: run an example
- `just test`: every crate's native suite, `just test-crate <package>` for one
- `just test-browser`: the suites that drive a real browser, which the others leave out
- `just fmt`: the pinned nightly format, never `cargo fmt`
