# Contributing

Thank you for helping improve the Server OS CLI.

## Scope

This repository contains the workstation CLI client. Keep contributions within that boundary. Changes to the control plane, host agent, operating-system runtime, installer, release publisher, or private deployment infrastructure belong in their respective projects and are not part of this repository.

## Before opening a pull request

1. Open an issue for substantial behavior or API-contract changes.
2. Keep changes focused and explain the operator problem they solve.
3. Add or update tests for parsing, routing, authorization feedback, configuration, and error handling as appropriate.
4. Update the README or architecture notes when user-visible behavior or trust boundaries change.
5. Never include real panel URLs, account data, access tokens, passwords, private keys, agent credentials, production logs, or customer data.

## Local checks

Install the Linux D-Bus development package when building on Linux, then run:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo build --release --locked
```

The same checks run in GitHub Actions on Linux, macOS, and Windows.

## Design expectations

- Keep credentials in the native OS credential store. Do not introduce plaintext token-file fallbacks.
- Require HTTPS for remote panels; keep loopback HTTP restricted to local development.
- Do not automatically replay non-idempotent mutations.
- Treat the control plane as the authority for authentication, permissions, entitlements, validation, and audit.
- Preserve explicit single-host defaults. Do not silently switch a user's default host.
- Keep Pro-facing client integrations clearly documented and server-authorized.
- Prefer bounded inputs, explicit versions, and clear confirmation for destructive actions.
- Avoid adding dependencies when the standard library or an existing dependency is sufficient.

## Pull request checklist

- [ ] The change is limited to the public CLI scope.
- [ ] Tests cover the changed behavior.
- [ ] Formatting, Clippy, tests, and build pass.
- [ ] Documentation reflects the actual command behavior.
- [ ] No secrets, private infrastructure details, or generated build artifacts are included.
