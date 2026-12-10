# Server OS CLI

A standalone Rust command-line client for managing a Server OS host from an administrator's workstation.

[![CI](https://github.com/alihd-tech/serveros-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/alihd-tech/serveros-cli/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

## What this project is

`serveros` connects to a Server OS panel over HTTPS and exposes a focused terminal workflow for setup, authentication, host status, application and service operations, job tracking, and diagnostics.

This repository contains the **workstation CLI client only**. It does not contain the Server OS control plane, host agent, operating-system runtime, installer, image publisher, signing keys, or private deployment infrastructure.

The CLI does not replace the host-local `os` recovery command installed on a Server OS machine. The two tools have different roles:

- `serveros`: runs on an administrator's workstation and communicates with the panel API.
- `os`: runs on a managed host for local setup, maintenance, and recovery.

## Community scope

The Community workflow is intentionally centered on one enrolled host:

- Connect to a panel and sign in, including authenticator-based MFA.
- Select and manage the local Server OS host.
- Inspect host status and run health checks.
- List applications, inspect logs, and start, stop, restart, or deploy an explicit application version.
- Inspect and control systemd services.
- Track asynchronous operations and job events.
- Query supported control-plane host logs.
- Open a local host terminal through the panel.

A Community or single-seat account sees the local host in the CLI's normal server inventory. It does not need to configure a fleet or add remote servers.

### Pro-gated client integrations

The source also contains client commands for capabilities exposed by eligible Pro deployments, including multi-server selection, remote file operations, database operations, remote disk diagnostics, server power operations, and remote terminal sessions.

These are **client integrations, not server-side Pro implementations**. The presence of a command in this repository does not grant an entitlement, bypass authorization, or make its backend available in Community. The panel and host agent remain responsible for enforcing identity, role, permission, entitlement, and operation policies. Multi-server selection additionally requires an eligible multi-server entitlement.

The public scope does not include fleet orchestration, AI, governance, Kubernetes orchestration, paid publishing, or OS Control implementations.

## Install

### Build from source

Install Rust using [rustup](https://rustup.rs/).

On Debian or Ubuntu, install the D-Bus development libraries:

```bash
sudo apt-get update
sudo apt-get install -y libdbus-1-dev pkg-config
```

On Fedora:

```bash
sudo dnf install dbus-devel pkgconf-pkg-config
```

Clone and install the CLI:

```bash
git clone https://github.com/alihd-tech/serveros-cli.git
cd serveros-cli
cargo install --path . --locked
```

The executable is named `serveros`.

On Linux, runtime credential storage requires a working session D-Bus and a Secret Service provider. macOS uses the native Keychain, and Windows uses the native Credential Manager.

### Install a verified release

When a binary is available on [GitHub Releases](https://github.com/alihd-tech/serveros-cli/releases), use the installer below. If no release is listed, use the source build above.

The release pipeline builds binaries for Linux x86_64/ARM64, macOS Intel/Apple silicon, and Windows x86_64. Installers use a user-writable directory and verify the downloaded archive against the release `SHA256SUMS`.

**Linux and macOS**

Download the installer, inspect it, then run it:

```bash
curl -fsSL https://raw.githubusercontent.com/alihd-tech/serveros-cli/main/install.sh -o install.sh
less install.sh
sh install.sh
```

Pin an exact release when needed:

```bash
sh install.sh --version v0.1.0
```

The default install location is `~/.local/bin/serveros`. The installer does not use sudo or modify shell startup files.

**Windows PowerShell**

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/alihd-tech/serveros-cli/main/install.ps1 -OutFile install.ps1
Get-Content .\install.ps1
.\install.ps1
```

Pin a release with `.\install.ps1 -Version v0.1.0`. The default location is `%LOCALAPPDATA%\Programs\ServerOS\bin\serveros.exe`.

Neither installer modifies a managed VPS, installs a host service, or changes firewall/network configuration. Add the install directory to your user PATH if it is not already present.

For platform details, manual checksum verification, GitHub artifact-attestation verification, runtime credential requirements, and source builds, see [the installation guide](docs/installation.md).

## Quick start

Initialize one panel connection:

```bash
serveros init
```

The wizard asks for the panel URL and account email, then prompts securely for the password and, when required, an authenticator code. It validates the sign-in flow, discovers the local host, and saves the default connection.

You can supply the non-secret connection details as arguments:

```bash
serveros init --url https://panel.example.com --email admin@example.com
```

Start with the everyday commands:

```bash
serveros status
serveros doctor
serveros apps list
serveros services list
serveros jobs list
```

The default target is the host selected during initialization. Community and single-seat accounts do not need a server selector.

## Everyday command guide

### Applications

```bash
serveros apps list
serveros apps show storefront
serveros apps logs storefront --lines 200
serveros apps start storefront
serveros apps restart storefront
serveros apps stop storefront
serveros apps deploy storefront --version v1.8.2
```

Deployments use an explicit version. If a deployment requires a migration backup, the CLI accepts the backup provider, database, and backup ID together:

```bash
serveros apps deploy storefront --version v1.8.2 \
  --migration-backup-provider mysql \
  --migration-backup-database storefront \
  --migration-backup-id BACKUP_ID
```

### System services

```bash
serveros services list
serveros services show nginx.service
serveros services logs nginx.service
serveros services restart nginx.service
serveros services start nginx.service
serveros services stop nginx.service
serveros services reload nginx.service
```

The server applies its existing administrator-role, service-permission, safety-policy, and audit checks.

### Operations and jobs

Application and service lifecycle requests may create durable operations:

```bash
serveros jobs list
serveros jobs show JOB_ID
serveros jobs events JOB_ID
serveros jobs watch JOB_ID
serveros jobs cancel JOB_ID
```

Use `--watch` on a supported mutation to follow its operation. Use `--timeout-seconds` to bound an explicit watch.

### Host logs

The logs command queries supported container and journal sources on the control-plane host:

```bash
serveros logs sources
serveros logs query --source container:api --level error --lines 300
serveros logs query --source journal:sshd.service --filter "Failed password"
```

These are control-plane host logs, not logs from an arbitrary selected remote VPS. Use `serveros apps logs` and `serveros services logs` for the selected host.

### Local terminal

```bash
serveros terminal connect
```

This opens the local host terminal through the panel. Remote terminal targets require an eligible multi-server entitlement.

## Advanced and entitlement-gated commands

The following command groups are available only when the connected deployment and account expose the corresponding capability:

| Command group | Capability |
| --- | --- |
| `serveros servers reboot`, `shutdown` | Pro runtime and server power-management entitlement |
| `serveros files ...` | Pro runtime and remote file-management entitlement |
| `serveros db ...` | Pro runtime and remote database-services entitlement |
| `serveros diagnostics ...` | Pro runtime and remote host-diagnostics entitlement |
| `serveros --server NAME ...` | Eligible multi-server entitlement |
| `serveros terminal targets` and `terminal connect NAME` | Eligible multi-server entitlement and host permissions |

For example, a Pro operator with multiple server seats can explicitly target another enrolled host:

```bash
serveros servers list
serveros --server production-web apps list
```

The default host is not silently changed by a one-off `--server` override. Mutating operations still require the appropriate server-side permissions and confirmation.

## Output and automation

Use JSON output for scripts:

```bash
serveros --json status
serveros --json apps list
```

Mutating commands prompt for confirmation. For a deliberate non-interactive operation, pass `--yes` and pin the intended target explicitly:

```bash
serveros --json --yes apps restart storefront
```

Use `serveros --help` and each command's `--help` output for the complete option reference. Some advanced command groups are intentionally omitted from the default help summary.

## Configuration and credentials

The CLI separates non-secret connection settings from authentication credentials.

- Panel origin and default host ID are stored in the platform configuration directory.
- On Unix, the configuration directory and file are restricted to the current user; the file is written atomically.
- Access and refresh tokens are stored in the native operating-system credential manager, not in `config.toml`.
- Passwords are prompted interactively and are not accepted as command-line arguments.
- The CLI fails closed if the native credential store is unavailable. It does not fall back to plaintext token files.
- Remote panel URLs must use HTTPS. Plain HTTP is accepted only for localhost or a loopback IP address.
- Redirects are disabled for API requests so credentials are not forwarded to a redirected origin.

Typical configuration locations:

| Platform | Configuration |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/serveros/config.toml`, usually `~/.config/serveros/config.toml` |
| macOS | Platform application-support directory |
| Windows | Platform configuration directory |

The server remains the security authority. It must enforce authentication, role and permission checks, feature entitlements, operation safety, and audit logging. Client-side checks are usability controls, not a substitute for server authorization.

## Architecture

At a high level, the CLI is a local client with a narrow HTTPS boundary:

```mermaid
flowchart TD
    OP[Administrator]
    CLI[serveros CLI]
    CFG[Local configuration]
    KEY[OS credential store]
    API[HTTPS API client]
    PANEL[Server OS control plane]
    AUTH[Authentication, RBAC and entitlement checks]
    AGENT[Enrolled host agent]
    HOST[Host services and applications]

    OP --> CLI
    CLI --> CFG
    CLI --> KEY
    CLI --> API
    API -->|HTTPS /api/v1| PANEL
    PANEL --> AUTH
    AUTH --> AGENT
    AGENT --> HOST
```

The CLI does not connect directly to an agent, require an agent token, or read a managed host's `.env`, Docker socket, or database credentials. The panel routes authorized operations to the enrolled host.

See [docs/architecture.md](docs/architecture.md) for the component boundaries, request flow, and security model.

## Development

Requirements:

- A current stable Rust toolchain.
- D-Bus development headers and `pkg-config` on Linux.
- A supported native credential-store backend for interactive integration testing.

Run the checks from the repository root:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
cargo build --release --locked
```

Pull requests run the same formatting, lint, test, and build checks on Linux, macOS, and Windows. See [CONTRIBUTING.md](CONTRIBUTING.md) before proposing a change.

Release preparation: [v0.1.0 source release notes](docs/releases/v0.1.0.md).

## License

This project is licensed under the MIT License. See [LICENSE](LICENSE).
