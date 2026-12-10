# Release process

The initial public release is source-first. Do not assume that a binary installer, public download endpoint, or publisher service exists.

## Prepare a release

1. Confirm the default branch is green on Linux, macOS, and Windows.
2. Review open security and dependency alerts.
3. Update the package version in `Cargo.toml`.
4. Regenerate and review `Cargo.lock` with Cargo.
5. Run formatting, Clippy, tests, and a release build with `--locked`.
6. Update the changelog or release notes with user-visible changes, compatibility notes, and known limitations.
7. Merge the release preparation to `main`.
8. Create an annotated tag `vX.Y.Z` from the reviewed commit and publish the source release notes.

## Distribution boundary

Do not copy private publisher scripts, signing keys, credentials, internal registry configuration, or deployment paths into this repository. Any future binary distribution workflow must be designed and reviewed independently, use least-privilege CI permissions, publish immutable versioned artifacts, and provide verifiable checksums and provenance.

The existing private Server OS download and signing infrastructure is not part of this public project.
