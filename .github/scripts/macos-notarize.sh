#!/bin/sh
# Notarize a macOS file with Apple, then staple the ticket to it.
#
#   macos-notarize.sh <file>       <file> is a stapleable item: a .pkg, .app or .dmg
#                                  (not a .zip, and not a bare Mach-O binary)
#
# It reads these environment variables (all set from GitHub secrets):
#
#   MACOS_NOTARY_APPLE_ID    the Apple ID (an email) of the developer account
#   MACOS_NOTARY_PASSWORD    an app-specific password for that Apple ID
#   MACOS_NOTARY_TEAM_ID     the 10-character Apple Developer Team ID
#
# When any of the three is empty the script does nothing and exits 0, so an
# unsigned / un-notarized build still works.
#
# Notarizing needs Apple to see the Developer ID signature, so sign the file
# first. A bare Mach-O binary (no bundle) cannot be stapled: notarize the .pkg
# that carries it instead, which this script does staple.
set -eu

file="${1:?usage: macos-notarize.sh <file>}"

if [ -z "${MACOS_NOTARY_APPLE_ID:-}" ] || [ -z "${MACOS_NOTARY_PASSWORD:-}" ] || [ -z "${MACOS_NOTARY_TEAM_ID:-}" ]; then
  echo "macos-notarize: notary credentials are not set; skipping $file (it is not notarized)."
  exit 0
fi

echo "macos-notarize: submitting $file to Apple..."
xcrun notarytool submit "$file" \
  --apple-id "$MACOS_NOTARY_APPLE_ID" \
  --password "$MACOS_NOTARY_PASSWORD" \
  --team-id "$MACOS_NOTARY_TEAM_ID" \
  --wait

echo "macos-notarize: stapling the ticket to $file..."
xcrun stapler staple "$file"
echo "macos-notarize: done with $file"
