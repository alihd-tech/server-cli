# Architecture and trust boundaries

## Purpose

The `serveros` executable is a workstation-side client. It turns operator commands into authenticated requests to the Server OS control-plane API. It is not a host agent, init system, runtime, or control-plane service.

## Component map

| Module | Responsibility |
| --- | --- |
| `cli.rs` | Command-line grammar, flags, and help |
| `dispatch.rs` | Command routing, target resolution, confirmations, and output |
| `config.rs` | Panel contexts, default host selection, URL validation, and local configuration |
| `credentials.rs` | Native OS credential-store access |
| `auth.rs` | Interactive sign-in, MFA, session status, and sign-out |
| `api.rs` | HTTPS API transport, bearer sessions, refresh, response handling, and bounded request retries |
| `onboarding.rs` | First-run panel connection and default host selection |
| `apps.rs`, `services.rs`, `jobs.rs`, `logs.rs` | Application, service, operation, and control-plane log workflows |
| `files.rs`, `database_services.rs`, `diagnostics.rs`, `terminal.rs` | Additional server APIs, subject to server-side capabilities and entitlements |
| `fleet.rs` | Client-side filtering of local versus eligible multi-server inventory |

## Request flow

```mermaid
flowchart TD
    OP[Operator]
    CMD[CLI parser and command dispatcher]
    CFG[Local config: panel origin and default host]
    KEY[OS keyring: access and refresh tokens]
    API[HTTPS API client]
    CP[Server OS control plane]
    POLICY[Authentication, RBAC, permissions and entitlements]
    AGENT[Enrolled host agent]
    HOST[Host applications and services]

    OP --> CMD
    CMD --> CFG
    CMD --> KEY
    CMD --> API
    API -->|HTTPS /api/v1| CP
    CP --> POLICY
    POLICY --> AGENT
    AGENT --> HOST
```

The panel is the routing and authorization boundary. The CLI does not open a direct connection to a host agent or use an agent credential.

## Local state and secrets

- The configuration file contains panel origins, context names, and default host identifiers. It does not contain access or refresh tokens.
- On Unix, configuration directories and files are restricted to the current user, and writes use a temporary file followed by an atomic rename.
- Tokens are stored through the platform's native credential manager: Secret Service on Linux, Keychain on macOS, and Credential Manager on Windows.
- If the native credential store cannot be read or written, the CLI returns an error rather than falling back to plaintext token storage.
- Password input is interactive and held in a zeroizing wrapper while the login request is made.
- Remote panel URLs require HTTPS. HTTP is accepted only for localhost or a loopback address. URL credentials, query strings, fragments, and arbitrary paths are rejected.
- HTTP redirects are disabled for API requests.

## Authorization model

The CLI may hide or reject a command when the connected panel reports that a capability is unavailable. These checks improve operator feedback; they are not a security boundary.

The control plane and host agent must independently enforce:
- account authentication and session validity;
- workspace membership and administrator roles;
- host-scoped permissions;
- Community or Pro feature entitlements;
- operation-specific validation and safety policy;
- audit events for sensitive operations.

A modified or independently compiled client must not be able to gain access by skipping a local check. The server must reject unauthorized requests.

Community mode is single-host oriented. It filters inventory to the local host and keeps the selected default host explicit. Multi-server targeting requires the corresponding server-reported entitlement and is never enabled merely because an account has a Pro label.

## Retry and mutation safety

The API client retries selected transient failures only for idempotent GET requests. It does not automatically replay mutations after a lost response because the server may already have committed the operation. Long-running operation tracking uses server-issued job identifiers and event cursors.

## Public source boundary

This repository publishes the CLI client and its build metadata. It intentionally excludes:
- control-plane and API server implementations;
- host agent and operating-system runtime;
- installer and image-building sources;
- release publisher scripts, signing material, and deployment credentials;
- fleet orchestration, AI, governance, Kubernetes orchestration, paid publishing, and OS Control implementations.

Some Pro-facing command clients are retained for compatibility with eligible deployments. Their presence does not publish or implement the corresponding server-side capability.
