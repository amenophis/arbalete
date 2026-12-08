#!/bin/zsh
# Signs a Chromium app built by build.sh, with the app's library in its framework's Libraries, as
# Arbalete signs its releases (decision 0006): no hardened runtime, no entitlements. Chrome's own
# sign_chrome.py needs a Developer ID: its library validation refuses a self-signed identity
# (decision 0020, section 8). Inner code first, then the framework, then the app.
#
#   engine/sign.sh <app> <identity, or - for ad hoc>
set -eu
app=${1:?usage: engine/sign.sh <app> <identity>}
identity=${2:?usage: engine/sign.sh <app> <identity>}
framework=("$app"/Contents/Frameworks/*.framework)
sign() { codesign --force --timestamp=none -s "$identity" "$1"; }
for code in "$framework"/Versions/Current/Libraries/*.dylib "$framework"/Versions/Current/Helpers/*; do
  sign "$code"
done
sign "$framework"
sign "$app"
codesign --verify --deep --strict "$app"
