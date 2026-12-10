#!/bin/sh
set -eu

REPOSITORY="alihd-tech/serveros-cli"
VERSION="latest"
INSTALL_DIR="${SERVEROS_INSTALL_DIR:-$HOME/.local/bin}"

usage() {
  cat <<'EOF'
Install the Server OS CLI for Linux or macOS.

Usage:
  install.sh [--version VERSION] [--install-dir DIRECTORY]

Options:
  --version VERSION       Install an exact release (for example v0.1.0).
                          Defaults to the latest stable GitHub release.
  --install-dir DIRECTORY Install for the current user. Defaults to
                          ~/.local/bin.
  --help                  Show this help.

The installer verifies the downloaded archive against the release SHA256SUMS.
It does not use sudo, modify shell profiles, or install anything on a remote VPS.
EOF
}

fail() {
  printf 'serveros installer: %s\n' "$*" >&2
  exit 1
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      [ "$#" -ge 2 ] || fail "--version requires a value"
      VERSION="$2"
      shift 2
      ;;
    --install-dir)
      [ "$#" -ge 2 ] || fail "--install-dir requires a directory"
      INSTALL_DIR="$2"
      shift 2
      ;;
    --help|-h)
      usage
      exit 0
      ;;
    *)
      fail "unknown option: $1 (use --help)"
      ;;
  esac
done

[ -n "$INSTALL_DIR" ] || fail "install directory cannot be empty"

OS="$(uname -s)"
ARCH="$(uname -m)"

case "$ARCH" in
  x86_64|amd64) ARCH="x86_64" ;;
  aarch64|arm64) ARCH="aarch64" ;;
  *) fail "unsupported CPU architecture: $ARCH" ;;
esac

case "$OS:$ARCH" in
  Linux:x86_64) TARGET="x86_64-unknown-linux-gnu" ;;
  Linux:aarch64) TARGET="aarch64-unknown-linux-gnu" ;;
  Darwin:x86_64) TARGET="x86_64-apple-darwin" ;;
  Darwin:aarch64) TARGET="aarch64-apple-darwin" ;;
  *) fail "unsupported platform: $OS/$ARCH" ;;
esac

command -v tar >/dev/null 2>&1 || fail "tar is required"
if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1; then
  fail "curl or wget is required"
fi

download() {
  url="$1"
  destination="$2"
  if command -v curl >/dev/null 2>&1; then
    curl --fail --location --silent --show-error --retry 3 --output "$destination" "$url"
  else
    wget --quiet --output-document="$destination" "$url"
  fi
}

if [ "$VERSION" = "latest" ]; then
  command -v curl >/dev/null 2>&1 || fail "curl is required to resolve the latest release"
  latest_url="$(curl --fail --location --silent --show-error --output /dev/null --write-out '%{url_effective}' "https://github.com/$REPOSITORY/releases/latest")" \
    || fail "could not resolve the latest release"
  case "$latest_url" in
    "https://github.com/$REPOSITORY/releases/tag/"*) VERSION="${latest_url##*/}" ;;
    "https://github.com/$REPOSITORY/releases"| "https://github.com/$REPOSITORY/releases/")
      fail "no published binary release found; build from source: https://github.com/$REPOSITORY#build-from-source"
      ;;
    *) fail "unexpected latest release URL: $latest_url" ;;
  esac
fi

case "$VERSION" in
  v*) ;;
  *) VERSION="v$VERSION" ;;
esac

printf '%s\n' "$VERSION" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$' \
  || fail "invalid release version: $VERSION"

ASSET="serveros-$VERSION-$TARGET.tar.gz"
BASE_URL="https://github.com/$REPOSITORY/releases/download/$VERSION"
TEMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/serveros-cli.XXXXXX")"
trap 'rm -rf "$TEMP_DIR"' 0 HUP INT TERM

printf 'Downloading Server OS CLI %s for %s...\n' "$VERSION" "$TARGET"
download "$BASE_URL/$ASSET" "$TEMP_DIR/$ASSET" || fail "could not download $ASSET; check https://github.com/$REPOSITORY/releases/tag/$VERSION or build from source"
download "$BASE_URL/SHA256SUMS" "$TEMP_DIR/SHA256SUMS" || fail "could not download SHA256SUMS"

EXPECTED="$(awk -v file="$ASSET" '$2 == file { print $1 }' "$TEMP_DIR/SHA256SUMS")"
EXPECTED_COUNT="$(printf '%s\n' "$EXPECTED" | awk 'NF { count++ } END { print count + 0 }')"
[ "$EXPECTED_COUNT" -eq 1 ] || fail "release checksum entry is missing or ambiguous for $ASSET"
[ "${#EXPECTED}" -eq 64 ] || fail "invalid SHA-256 entry for $ASSET"
case "$EXPECTED" in
  *[!0-9a-fA-F]*) fail "invalid SHA-256 entry for $ASSET" ;;
esac

if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL="$(sha256sum "$TEMP_DIR/$ASSET" | awk '{ print $1 }')"
elif command -v shasum >/dev/null 2>&1; then
  ACTUAL="$(shasum -a 256 "$TEMP_DIR/$ASSET" | awk '{ print $1 }')"
else
  fail "sha256sum or shasum is required to verify the download"
fi

[ "$ACTUAL" = "$EXPECTED" ] || fail "SHA-256 verification failed for $ASSET"

tar -xzf "$TEMP_DIR/$ASSET" -C "$TEMP_DIR" serveros \
  || fail "could not extract the serveros executable"
[ -f "$TEMP_DIR/serveros" ] || fail "release archive does not contain serveros"

mkdir -p "$INSTALL_DIR"
cp "$TEMP_DIR/serveros" "$INSTALL_DIR/.serveros.$$"
chmod 0755 "$INSTALL_DIR/.serveros.$$"
mv -f "$INSTALL_DIR/.serveros.$$" "$INSTALL_DIR/serveros"

printf 'Installed Server OS CLI %s at %s/serveros\n' "$VERSION" "$INSTALL_DIR"
"$INSTALL_DIR/serveros" --version
case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) printf 'Add this directory to your PATH: %s\n' "$INSTALL_DIR" ;;
esac
printf 'Run: serveros init\n'
