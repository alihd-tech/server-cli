# Release process

## Before tagging

1. Confirm the default branch is green on Linux, macOS, and Windows.
2. Confirm the dependency-audit job passes for advisories, licenses, dependency bans, and package sources.
3. Review open security and dependency alerts.
4. Update the package version in `Cargo.toml` and regenerate `Cargo.lock` with Cargo.
5. Run formatting, Clippy, tests, and a release build with `--locked`.
6. Add `docs/releases/vX.Y.Z.md` with user-visible changes, supported platforms, installation instructions, compatibility notes, and known limitations.
7. Merge the release preparation to `main` and run the Release workflow on `main` to validate and build all five targets without publishing.

## Publish

Create an annotated tag `vX.Y.Z` pointing to the reviewed commit on `main`. The Release workflow then:

1. Verifies that the tag version matches `Cargo.toml`.
2. Re-runs formatting, Clippy, and tests.
3. Builds the supported target matrix:
   - Linux x86_64 and aarch64 (GNU/glibc);
   - macOS x86_64 and Apple silicon;
   - Windows x86_64.
4. Packages each executable with the project README and MIT license.
5. Generates and verifies a SHA-256 checksum manifest.
6. Creates GitHub build-provenance attestations for the release assets and checksum manifest.
7. Publishes the versioned assets and release notes to GitHub Releases.

No long-lived signing key or repository secret is required for build provenance. The workflow uses GitHub's OIDC-backed attestation service with narrowly scoped job permissions.

## Verify a release

Download the platform archive and `SHA256SUMS` from the same GitHub release, then run:

```bash
sha256sum --check --ignore-missing SHA256SUMS
```

Confirm the archive you downloaded is listed as `OK`. To verify every checksum without `--ignore-missing`, first download all release archives.

To independently verify the GitHub build provenance for an asset, install a recent GitHub CLI and run:

```bash
gh attestation verify ./serveros-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz --repo alihd-tech/serveros-cli
```

Replace the example filename with the exact asset for the target platform.

## Distribution boundary

Do not copy private publisher scripts, signing keys, credentials, internal registry configuration, or deployment paths into this repository. Release artifacts are workstation CLI binaries only. They are not Server OS host installers and do not install the host agent, runtime, control plane, or operating-system components.

Tags are immutable release identifiers. Do not move or reuse a published version tag. Correct a published release with a new patch version and a new tag.
