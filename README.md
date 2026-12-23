# beet_adapters

Adapters connecting [Beet](https://github.com/mrchantey/beet) to the services an organization already uses, each in the same shape.

A downstream of Beet, depended on by path, so clone the two side by side, with `beet_fork`, which Beet itself depends on:

```sh
git clone https://github.com/mrchantey/beet
git clone https://github.com/mrchantey/beet_fork
git clone https://github.com/mrchantey/beet_adapters
```

## Layout

- `beet_adapters`: the root crate, re-exporting each adapter behind a feature named for its product. Nothing is on by default, and `AdaptersPlugin` registers whatever is enabled.
- `crates/beet_adapter_core`: what every adapter shares.

This repository's own beet binary (`just cli`) is the stock runner plus `AdaptersPlugin`, serving `main.bsx`.

```sh
just cli --help
just test
```
