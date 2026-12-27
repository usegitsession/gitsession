#!/bin/sh
# Import an Apple "Developer ID" signing certificate into a temporary keychain,
# so the Release workflows can sign the macOS binaries and installers.
#
# It reads these environment variables (all set from GitHub secrets):
#
#   MACOS_CERT_P12        base64 of a .p12 file holding both the
#                         "Developer ID Application" and "Developer ID Installer"
#                         certificates with their private keys
#   MACOS_CERT_PASSWORD   the password the .p12 was exported with
#
# When MACOS_CERT_P12 is empty the script does nothing and exits 0, so an
# unsigned build still works: NO `security` command runs in that case, so the
# runner's own keychains are never touched.
#
# On success it creates a temporary keychain, adds it to the search list, and
# leaves it unlocked for the rest of the job. Nothing here writes to a developer's
# own machine: it is meant for the throwaway CI runner. The keychain password is
# a random throwaway and never leaves the runner.
set -eu

if [ -z "${MACOS_CERT_P12:-}" ]; then
  echo "macos-keychain-import: MACOS_CERT_P12 is not set; skipping (the build stays unsigned)."
  exit 0
fi
if [ -z "${MACOS_CERT_PASSWORD:-}" ]; then
  echo "::error::MACOS_CERT_P12 is set but MACOS_CERT_PASSWORD is empty." >&2
  exit 1
fi

keychain="$RUNNER_TEMP/signing.keychain-db"
keychain_password="$(uuidgen)"
cert_p12="$RUNNER_TEMP/cert.p12"

# Decode the certificate without letting its bytes reach the log.
printf '%s' "$MACOS_CERT_P12" | base64 --decode > "$cert_p12"

security create-keychain -p "$keychain_password" "$keychain"
# Do not time out while the job runs.
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"

security import "$cert_p12" -k "$keychain" -P "$MACOS_CERT_PASSWORD" \
  -T /usr/bin/codesign -T /usr/bin/productsign -T /usr/bin/productbuild -T /usr/bin/pkgbuild

# Let codesign/productsign use the imported key without an interactive prompt.
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" >/dev/null

# Put the new keychain first, keeping the login keychain in the search list.
security list-keychains -d user -s "$keychain" $(security list-keychains -d user | sed 's/[" ]//g')

rm -f "$cert_p12"

echo "macos-keychain-import: imported signing identities:"
security find-identity -v "$keychain" || true
