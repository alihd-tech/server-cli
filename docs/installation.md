# Installation

The `serveros` CLI is a workstation-side management client. Install it on the administrator's computer, not on the managed VPS. It communicates with a Server OS panel over HTTPS.

## Supported release binaries

| Platform | Release target | Archive |
| --- | --- | --- |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | `.tar.gz` |
| Linux ARM64 | `aarch64-unknown-linux-gnu` | `.tar.gz` |
| macOS Intel | `x86_64-apple-darwin` | `.tar.gz` |
| macOS Apple silicon | `aarch64-apple-darwin` | `.tar.gz` |
| Windows x86_64 | `x86_64-pc-windows-msvc` | `.zip` |

Linux release binaries are built on Ubuntu 22.04 and target the GNU/glibc ABI. Other Linux distributions must provide a compatible glibc runtime. Windows ARM64 and Linux 32-bit are not included in the initial binary matrix; build from source on those systems if supported by their Rust target and credential-store backend.

## Linux and macOS

The installer requires `curl` or `wget`, `tar`, and a SHA-256 utility (`sha256sum` or `shasum`). It downloads the platform archive and checksum manifest over HTTPS, verifies the archive hash, extracts only the expected `serveros` executable, and installs it into a user-writable directory.

Download and inspect the script before running it:

```bash
curl -fsSL https://raw.githubusercontent.com/alihd-tech/serveros-cli/main/install.sh -o install.sh
less install.sh
sh install.sh
```

Install a pinned version:

```bash
sh install.sh --version v0.1.0
```

Choose another installation directory:

```bash
sh install.sh --install-dir "$HOME/bin"
```

The default location is `$HOME/.local/bin/serveros`. The installer does not use sudo, edit shell startup files, or change any remote host. If the directory is not already on your PATH, add it to your shell configuration. For example, for Bash or Zsh:

```bash
export PATH="$HOME/.local/bin:$PATH"
```

## Windows

Use PowerShell to download, inspect, and run the installer:

```powershell
Invoke-WebRequest https://raw.githubusercontent.com/alihd-tech/serveros-cli/main/install.ps1 -OutFile install.ps1
Get-Content .\\install.ps1
.\\install.ps1
```

Install a pinned version:

```powershell
.\\install.ps1 -Version v0.1.0
```

Choose a different destination:

```powershell
.\\install.ps1 -InstallDir "$HOME\\bin"
```

The default location is `%LOCALAPPDATA%\\Programs\\ServerOS\\bin`. The installer does not require administrator privileges and does not change the system PATH. Add the installation directory to your user PATH if you want to invoke `serveros` from any terminal.

## Verify release integrity and provenance

The installers verify the downloaded archive against the `SHA256SUMS` manifest published with the release. For manual verification, download the archive and checksum manifest into the same directory and run:

```bash
sha256sum --check SHA256SUMS
```

On macOS, use `shasum -a 256` to calculate the archive hash and compare it with its line in `SHA256SUMS`.

Each release also publishes a GitHub build-provenance attestation. To verify an asset independently, use a recent GitHub CLI:

```bash
gh attestation verify ./serveros-v0.1.0-x86_64-unknown-linux-gnu.tar.gz --repo alihd-tech/serveros-cli
```

Replace the sample filename with the downloaded asset. A checksum detects accidental or in-transit corruption; the GitHub attestation provides an independently verifiable build-origin statement.

## Runtime credentials

The CLI never stores access or refresh tokens in its TOML configuration and does not fall back to plaintext token files.

- Linux uses the Secret Service API over the user's session D-Bus. A Secret Service provider (for example GNOME Keyring or KeePassXC with Secret Service integration) must be installed and unlocked.
- macOS uses the native Keychain.
- Windows uses the native Credential Manager.

A minimal/headless Linux session without a Secret Service provider cannot complete credential storage. Use a supported desktop keyring provider or run the CLI in a user session that exposes Secret Service. Do not work around this by writing access tokens to files.

## Build from source

Install a stable Rust toolchain using [rustup](https://rustup.rs/).

On Debian or Ubuntu:

```bash
sudo apt-get update
sudo apt-get install -y libdbus-1-dev pkg-config
```

On Fedora:

```bash
sudo dnf install dbus-devel pkgconf-pkg-config
```

Then:

```bash
git clone https://github.com/alihd-tech/serveros-cli.git
cd serveros-cli
cargo install --path . --locked
```

Run `serveros --help` for command reference and `serveros init` to connect to a panel.

## Uninstall

Remove only the workstation executable:

- Linux/macOS: `rm -f "$HOME/.local/bin/serveros"`
- Windows: `Remove-Item "$env:LOCALAPPDATA\\Programs\\ServerOS\\bin\\serveros.exe"`

The CLI configuration and credentials are stored separately by the operating system. Uninstalling the executable does not remove panel contexts or credentials; remove those separately using the CLI's sign-out/context commands or the operating system's credential manager.
