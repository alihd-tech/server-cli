# Security policy

## Reporting a vulnerability

Please do not report security vulnerabilities in public issues or pull requests.

Use GitHub's private vulnerability reporting flow for this repository (Security → Advisories → Report a vulnerability) when it is available. If private reporting is not enabled, contact the repository maintainer through the private contact method listed on the maintainer's GitHub profile and include only the minimum details needed to reproduce the issue.

Please allow time for investigation and a coordinated fix before publishing technical details.

## Scope

Security reports relevant to this repository include:
- credential handling or accidental secret disclosure;
- panel URL validation, TLS, or redirect handling;
- authentication/session handling;
- unsafe command construction or path handling;
- authorization assumptions that could cause the client to misrepresent server-enforced controls;
- dependency vulnerabilities affecting the shipped CLI.

The CLI is a client. Authorization, permissions, entitlements, host isolation, and audit enforcement must also be implemented by the Server OS control plane and host agent. A client-side check is not a substitute for server-side enforcement.

## Supported versions

Security fixes are developed against the latest source on the default branch. When a tagged release is published, consult its release notes for the exact source revision and any security advisories.
