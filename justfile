# beet_adapters workflows.

# `rustfmt.toml` uses nightly-only options, so formatting needs a nightly
# toolchain. Pinned to match `../beet` so both trees format identically;
# bump the two together.
fmt-toolchain := 'nightly-2026-07-02'

# List recipes.
default:
	@just --list

#     just cli --help
#     just cli --entry=crates/discord/examples/command_demo.bsx
#
# This repo's beet cli: the stock runner plus every adapter, serving `main.bsx`.
cli *args:
	cargo run --all-features -- {{args}}

# Format every workspace member with the pinned nightly. Never `cargo fmt`.
fmt *args:
	#!/usr/bin/env bash
	set -euo pipefail
	# bare `cargo fmt` on stable silently drops every nightly-only option in
	# `rustfmt.toml`, reformatting the whole tree into a huge bogus diff.
	rustup toolchain list | grep -q '^{{ fmt-toolchain }}' \
		|| rustup toolchain install {{ fmt-toolchain }} --profile minimal --component rustfmt
	# `-p`, not `--all`: `--all` also formats path dependencies, ie `../beet`
	members=$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[].name | "-p " + .')
	cargo +{{ fmt-toolchain }} fmt $members {{ args }}

# The native suite of every crate, every example scene loaded among it (the beet harness; pass `--snap` to update snapshots).
test *args:
	cargo test --workspace --all-features {{args}}

# One crate's native suite, ie `just test-crate beet_adapters_discord`.
test-crate name *args:
	cargo test -p {{name}} --all-features {{args}}

# The suites that drive a real browser over pages of their own, wanting `chromedriver` on the path.
test-browser *args:
	cargo test -p beet_adapters_core --all-features {{args}} -- --include-ignored --include '*site*'
	cargo test -p beet_adapters_airbnb --all-features {{args}} -- --include-ignored --include '*mock*'
	cargo test -p beet_adapters_booking_com --all-features {{args}} -- --include-ignored --include '*mock*'
