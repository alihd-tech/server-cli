#!/bin/sh
set -eu

root="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' 0
mkdir "$tmp/bin" "$tmp/package"
target=x86_64-unknown-linux-gnu
export MOCK_ASSET="serveros-v0.1.0-$target.tar.gz"
export MOCK_FIXTURES="$tmp"

cat >"$tmp/bin/uname" <<'EOF'
#!/bin/sh
case "$1" in
  -s) echo Linux ;;
  -m) echo x86_64 ;;
  *) exit 1 ;;
esac
EOF

cat >"$tmp/bin/curl" <<'EOF'
#!/bin/sh
set -eu
output=
url=
while [ "$#" -gt 0 ]; do
  case "$1" in
    --output) output=$2; shift ;;
    --write-out|--retry) shift ;;
    https://*) url=$1 ;;
  esac
  shift
done
case "$url" in
  */releases/latest)
    case "$MOCK_MODE" in
      empty) printf '%s' 'https://github.com/alihd-tech/serveros-cli/releases' ;;
      *) printf '%s' 'https://github.com/alihd-tech/serveros-cli/releases/tag/v0.1.0' ;;
    esac
    ;;
  */"$MOCK_ASSET")
    [ "$MOCK_MODE" != missing ] || exit 22
    cp "$MOCK_FIXTURES/$MOCK_ASSET" "$output"
    ;;
  */SHA256SUMS)
    if [ "$MOCK_MODE" = mismatch ]; then
      printf '%064d  %s\n' 0 "$MOCK_ASSET" >"$output"
    else
      cp "$MOCK_FIXTURES/SHA256SUMS" "$output"
    fi
    ;;
  *) exit 1 ;;
esac
EOF

cat >"$tmp/package/serveros" <<'EOF'
#!/bin/sh
[ "$1" = --version ] && echo 'serveros 0.1.0'
EOF
chmod +x "$tmp/bin/uname" "$tmp/bin/curl" "$tmp/package/serveros"
tar -czf "$tmp/$MOCK_ASSET" -C "$tmp/package" serveros
(cd "$tmp" && sha256sum "$MOCK_ASSET" >SHA256SUMS)
export PATH="$tmp/bin:$PATH"

check_failure() {
  mode=$1
  message=$2
  shift 2
  if MOCK_MODE="$mode" sh "$root/install.sh" --install-dir "$tmp/$mode" "$@" >"$tmp/log" 2>&1; then
    echo "Expected failure for $mode" >&2
    exit 1
  fi
  grep -F "$message" "$tmp/log"
  [ ! -e "$tmp/$mode" ]
}

check_failure empty 'no published binary release found'
check_failure missing 'could not download serveros-v0.1.0-' --version v0.1.0
check_failure mismatch 'SHA-256 verification failed'
MOCK_MODE=ok sh "$root/install.sh" --install-dir "$tmp/latest"
MOCK_MODE=ok sh "$root/install.sh" --install-dir "$tmp/pinned" --version v0.1.0
"$tmp/latest/serveros" --version
"$tmp/pinned/serveros" --version
