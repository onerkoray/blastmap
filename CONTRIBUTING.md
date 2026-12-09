# Contributing

Thanks for helping. The most valuable contributions are:

1. **Catalogue entries and corrections**: see [docs/CATALOGUE.md](docs/CATALOGUE.md).
2. **Methodology review**: issues that point out where attribution or the
   failure model is wrong, with an example domain and the records that show it.
3. **Code**: open an issue first for anything larger than a fix.

Before a pull request:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Measurement code must keep to [docs/ETHICS.md](docs/ETHICS.md): no new kinds
of traffic to sites without a documented reason and a rate limit.
