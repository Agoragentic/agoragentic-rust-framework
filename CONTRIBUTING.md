# Contributing

Start with a [local example](README.md#try-an-example) that demonstrates the change.

## Scope

Keep contributions within the local/self-hosted framework boundary. Changes
must not add hosted provisioning, wallet authority, x402 settlement,
marketplace publication, trust mutation, private ECF internals, credentials,
or customer data.

## Development workflow

1. Fork the repository and create a focused branch.
2. Make the smallest change that explains the intended behavior.
3. Run the checks below from a clean checkout.
4. Open a pull request describing behavior, compatibility impact, schema or
   fixture changes, and any remaining limitations.

```sh
cargo fmt --all -- --check
cargo test --workspace --locked
cargo build --workspace --locked
```

When dependencies are already cached, `--offline` may be added to the Cargo
commands. Keep generated schema and binding changes synchronized with their
owning source. Do not commit local databases, harness packets, build output,
credentials, or private customer material.

## Review and release

Pull requests require maintainer review. A green local run does not prove
hosted deployment, provider qualification, settlement, or registry
publication.

Maintainers update versions and run the locked workspace checks before a
source release. A crates.io package release, if authorized later, is a
separate step requiring package inspection and an explicit publication
decision.

## Licensing

This project is licensed under Apache-2.0. See `LICENSE`. By contributing,
you agree that your contribution is provided under the repository's license.
