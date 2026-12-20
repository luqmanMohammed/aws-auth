#!/bin/sh
# Install or update aws-auth from the GitHub releases. Rerun it to update.
#
#   curl -fsSL https://raw.githubusercontent.com/luqmanMohammed/aws-auth/main/scripts/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- --version v0.7.0 --dir /usr/local/bin

set -eu

repo="luqmanMohammed/aws-auth"
version=latest
dir="$HOME/.local/bin"

die() {
    echo "aws-auth install: $*" >&2
    exit 1
}

usage() {
    cat <<EOF
Usage: install.sh [--version vX.Y.Z] [--dir DIR]

  --version  release tag to install (default: latest)
  --dir      directory to install aws-auth into (default: ~/.local/bin)
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version) [ $# -ge 2 ] || die "--version needs a value"; version="$2"; shift 2 ;;
        --dir) [ $# -ge 2 ] || die "--dir needs a value"; dir="$2"; shift 2 ;;
        -h | --help) usage; exit 0 ;;
        *) usage >&2; die "unknown argument: $1" ;;
    esac
done

case "$(uname -s)/$(uname -m)" in
    Linux/x86_64 | Linux/amd64) platform=linux_x64 ;;
    Linux/aarch64 | Linux/arm64) platform=linux_arm64 ;;
    Darwin/arm64) platform=macos_arm64 ;;
    *) die "no release build for $(uname -s) $(uname -m); build from source instead" ;;
esac
asset="aws-auth_${platform}.tar.gz"

if command -v curl >/dev/null 2>&1; then
    fetch() { curl -fsSL "$1"; }
    fetch_to() { curl -fsSL -o "$2" "$1"; }
    resolve() { curl -fsSLI -o /dev/null -w '%{url_effective}' "$1"; }
elif command -v wget >/dev/null 2>&1; then
    fetch() { wget -qO- "$1"; }
    fetch_to() { wget -qO "$2" "$1"; }
    resolve() { wget -S --spider "$1" 2>&1 | sed -n 's/^ *[Ll]ocation: *\([^ ]*\).*/\1/p' | tail -n 1; }
else
    die "needs curl or wget"
fi

if command -v sha256sum >/dev/null 2>&1; then
    sha256() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then
    sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
else
    die "needs sha256sum or shasum"
fi

# The latest release is found through the web redirect rather than the API, which allows
# only 60 unauthenticated requests an hour per IP address.
case "$version" in
    latest)
        tag="$(resolve "https://github.com/$repo/releases/latest")" || die "could not find the latest release"
        tag="${tag##*/}"
        ;;
    v*) tag="$version" ;;
    *) tag="v$version" ;;
esac
case "$tag" in
    v[0-9]*) ;;
    *) die "could not find the latest release" ;;
esac
download="https://github.com/$repo/releases/download/$tag"

target="$dir/aws-auth"
if [ -x "$target" ] && [ "$("$target" --version 2>/dev/null)" = "aws-auth ${tag#v}" ]; then
    echo "aws-auth $tag is already installed at $target"
    exit 0
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "Downloading aws-auth $tag ($platform)"
sums="$(fetch "$download/SHA256SUMS")" || die "release $tag not found, or it has no SHA256SUMS"
digest="$(printf '%s\n' "$sums" | awk -v asset="$asset" '$2 == asset || $2 == "*" asset { print $1; exit }')"
[ -n "$digest" ] || die "release $tag has no $asset"
fetch_to "$download/$asset" "$tmp/$asset"
[ "$(sha256 "$tmp/$asset")" = "$digest" ] || die "checksum mismatch for $asset"
tar -xzf "$tmp/$asset" -C "$tmp" aws-auth

mkdir -p "$dir"
# A rename within the directory, so a running aws-auth is never half overwritten.
cp "$tmp/aws-auth" "$target.new"
chmod 755 "$target.new"
mv -f "$target.new" "$target"
echo "Installed aws-auth $tag to $target"

case ":$PATH:" in
    *":$dir:"*) ;;
    *) echo "Add $dir to your PATH to run aws-auth" ;;
esac
