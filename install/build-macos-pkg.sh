#!/bin/sh
# Build a macOS .pkg installer for gitsession.
#
#   build-macos-pkg.sh <gitsession-binary> <version> <output.pkg>
#
# The installer puts the gitsession program in /usr/local/bin (the Installer app
# asks for an administrator password, since that folder needs it). After it runs,
# a new terminal has `gitsession` on its PATH; run `gitsession init --install`
# once to let each terminal switch accounts.
#
# The package is signed when the environment variable MACOS_SIGN_IDENTITY_INSTALLER
# names a "Developer ID Installer" identity in the keychain; otherwise it is
# unsigned, and macOS Gatekeeper asks the user to allow it the first time
# (System Settings > Privacy & Security).
set -eu

bin="${1:?usage: build-macos-pkg.sh <gitsession-binary> <version> <output.pkg>}"
version="${2:?usage: build-macos-pkg.sh <gitsession-binary> <version> <output.pkg>}"
out="${3:?usage: build-macos-pkg.sh <gitsession-binary> <version> <output.pkg>}"

[ -f "$bin" ] || { echo "build-macos-pkg: no such binary: $bin" >&2; exit 1; }

# pkgbuild writes scratch files next to a relative output path; use an absolute one.
case "$out" in /*) ;; *) out="$PWD/$out" ;; esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Lay the files out under the install root, exactly where they go on disk.
root="$work/root"
mkdir -p "$root/usr/local/bin"
cp "$bin" "$root/usr/local/bin/gitsession"
chmod 755 "$root/usr/local/bin/gitsession"
# Drop extended attributes, so no ._ AppleDouble files end up in the payload.
xattr -cr "$root" 2>/dev/null || true

mkdir -p "$(dirname "$out")"

set -- \
  --root "$root" \
  --identifier com.usegitsession.gitsession \
  --version "$version" \
  --install-location /
[ -n "${MACOS_SIGN_IDENTITY_INSTALLER:-}" ] && set -- "$@" --sign "$MACOS_SIGN_IDENTITY_INSTALLER"

pkgbuild "$@" "$out"
echo "build-macos-pkg: wrote $out"
