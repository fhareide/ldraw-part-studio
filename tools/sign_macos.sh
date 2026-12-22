#!/bin/bash
# Sign the macOS app with the project's own certificate:  tools/sign_macos.sh "dist/LDraw Part Studio.app"
#
# macOS remembers what the user allowed an app (the Documents and Downloads folders) by its
# signature. An ad-hoc signature is a new one in every build, so after each update macOS would ask
# again; with one certificate for every version it doesn't. The certificate is self-signed: the
# secrets MACOS_SIGN_P12 (the .p12 in base64) and MACOS_SIGN_PASSWORD. Gatekeeper still sees an
# unidentified developer: only a paid Apple Developer ID and notarization change that.
# Without the secrets (a fork) the app gets an ad-hoc signature.
set -euo pipefail
app="$1"
if [ -z "${MACOS_SIGN_P12:-}" ]; then
  echo "::warning::No MACOS_SIGN_P12 secret: the app gets an ad-hoc signature"
  codesign --force --deep --sign - "$app"
  exit 0
fi
# It changes the keychain search list and, if need be, what the system trusts.
[ -n "${GITHUB_ACTIONS:-}" ] || { echo "Only for GitHub's build machines"; exit 1; }
tmp="$RUNNER_TEMP"
kc="$tmp/sign.keychain-db"
kcpass=$(openssl rand -hex 16)
trap 'rm -f "$tmp/sign.p12"' EXIT
printf '%s' "$MACOS_SIGN_P12" | base64 --decode > "$tmp/sign.p12"
security create-keychain -p "$kcpass" "$kc"
security set-keychain-settings -lut 3600 "$kc"
security unlock-keychain -p "$kcpass" "$kc"
security import "$tmp/sign.p12" -k "$kc" -P "$MACOS_SIGN_PASSWORD" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple: -s -k "$kcpass" "$kc" > /dev/null
security list-keychains -d user -s "$kc" $(security list-keychains -d user | tr -d '"')
id=$(security find-certificate -a -Z "$kc" | awk '/SHA-1 hash:/ {print $3; exit}')
[ -n "$id" ] || { echo "::error::The certificate is not in the signing keychain"; exit 1; }

sign() { codesign --force --deep --timestamp=none --keychain "$kc" --sign "$id" "$app"; }
if ! sign; then  # a self-signed certificate codesign will not use until it is trusted for signing
  security find-certificate -p "$kc" > "$tmp/sign.cer"
  sudo security add-trusted-cert -d -r trustRoot -p codeSign -k /Library/Keychains/System.keychain "$tmp/sign.cer"
  sign
fi
codesign --verify --deep --strict --verbose=2 "$app"
codesign --display --requirements - "$app"  # what macOS remembers: the same in every version
