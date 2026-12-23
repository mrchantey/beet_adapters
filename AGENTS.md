# beet_adapters

Adapters connecting Beet to the services an organization already uses

## Context

This repository builds on Beet, which sits beside it at `../beet`. Before working here, read `../beet/AGENTS.md` whole and the descriptions of Beet's skills, `../beet/.agents/skills/*/SKILL.md`, and follow them, and every skill that applies, as if working in Beet, as Beet's own instructions build on the global ones. This file holds only what differs here, and wins where the two conflict.

What differs from Beet's conventions:

- Depend on the `beet` facade, never the individual crates: external `#[action]`/`#[template]` macro expansions emit `beet::` paths, which only resolve against the facade. Direct bevy paths go through `beet::exports::bevy`.
- Tests use `#[beet::test]` and `beet::test_main!()`, the facade re-exports of the beet_core harness; the `test_main!` invocation is `#[cfg(test)]` gated so a plain build does not need the facade's `testing` feature.
- A downstream need alone is no reason to add to beet: upstream only what beet's existing model already wants, saying which concept it extends, in `../beet`, left unstaged there for review.

## Adapters

- The root crate is a facade over `crates/*`. A crate is a vendor's where its products share a sign-in (`beet_google`), else the product's own (`beet_slack`), and depends on `beet_adapter_core`, never on the root.
- A feature is a product, never a company (`gmail`, `google_drive`), under the same name in the root and in the vendor's crate. `default` stays empty, and there is no `all`: that is cargo's `--all-features`.
- Repository, crate and feature names are snake case.
- Every crate takes `beet` from the workspace with no features of its own, so beet compiles once.
- This repository is public: a fixture is invented or taken from a vendor's published examples, and holds no real person, account or token.

## Commands

- `just cli <args>`: this repo's beet binary, the stock runner plus `AdaptersPlugin`, serving `main.bsx`
- `just test`: every crate's native suite, `just test-crate <name>` for one
- `just fmt`: the pinned nightly format, never `cargo fmt`
