#!/bin/zsh
# Builds Chromium with Arbalete's engine (decision 0020): fetches the release tag in
# ./chromium-version, puts ./arbalete in its src and applies ./patches, then builds `chrome`.
#
#   engine/build.sh <work dir> [output name]
#
# The work dir keeps the checkout (src, ~35 GB) and gclient's cache between builds, so the next
# tag only downloads what changed and a change to ./arbalete rebuilds in seconds. A first build
# takes about two hours on an M5. OFFICIAL=1 makes a release build: the first takes two to three
# hours, then a change to ./arbalete rebuilds in about a minute and a half, most of it linking.
# Prints the path of the app built; the checkout stays patched, to build again with autoninja.
#
# The app is Arbalete's development bundle, "Arbalete Dev", as `mise run app` makes it on CEF: its
# own identifier, icon and data folder, away from an installed Arbalete's. ARBALETE_BUNDLE_ID,
# ARBALETE_BUNDLE_NAME and ARBALETE_ICON name a release's, as `mise run release` does.
set -eu
here=${0:A:h}
work=${1:?usage: engine/build.sh <work dir> [output name]}
out=out/${2:-Arbalete}
tag=$(<"$here/chromium-version")
src=$work/src
mkdir -p "$work"
# Chromium builds with Xcode, not the Command Line Tools.
export DEVELOPER_DIR=${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer} DEPOT_TOOLS_METRICS=0

command -v gclient > /dev/null || {
  [ -d "$work/depot_tools" ] ||
    git clone -q --depth 1 https://chromium.googlesource.com/chromium/tools/depot_tools.git "$work/depot_tools"
  export PATH="$work/depot_tools:$PATH"
}

# The previous build's engine comes out first: the checkout moves to another tag only clean.
if [ -d "$src/.git" ]; then
  for patch in "$here"/patches/*.patch(N); do
    if git -C "$src" apply -R --check "$patch" 2> /dev/null; then git -C "$src" apply -R "$patch"; fi
  done
  # A first build stopped before its checkout has no files to restore yet.
  if git -C "$src" rev-parse -q --verify HEAD > /dev/null; then
    git -C "$src" checkout -q -- chrome/app/theme/chromium
  fi
  rm -rf "$src/arbalete"
fi

# Only the tag, at depth 1, then the dependencies three at a time through a cache: more, or a
# whole history, hits googlesource's anonymous quota (HTTP 429).
if [ "$(git -C "$src" describe --tags --exact-match 2> /dev/null)" != "$tag" ]; then
  [ -d "$src/.git" ] || {
    git init -q "$src"
    git -C "$src" remote add origin https://chromium.googlesource.com/chromium/src.git
  }
  cat > "$work/.gclient" <<GCLIENT
solutions = [{"name": "src", "url": "https://chromium.googlesource.com/chromium/src.git", "managed": False}]
target_os = ["mac"]
cache_dir = "$work/cache"
GCLIENT
  git -C "$src" fetch -q --depth=1 --no-tags origin "+refs/tags/${tag}:refs/tags/${tag}"
  git -C "$src" checkout -q "$tag"
  for attempt in 1 2 3 4 5; do
    if (cd "$work" && gclient sync --no-history -D -j 3); then break; fi
    if [ $attempt = 5 ]; then echo "gclient sync failed" >&2; exit 1; fi
    echo "gclient sync failed (attempt $attempt), retrying in 3 minutes" >&2
    sleep 180
  done
fi

# By content, and dated now: ninja rebuilds whatever differs, even a file edited in src since.
rsync -r --checksum --delete "$here/arbalete/" "$src/arbalete/"
# The app's AppleScript dictionary, in place of Chrome's (patches/10-chrome_BUILD-gn.patch).
cp "$here/../app/resources/mac/Arbalete.sdef" "$src/arbalete/scripting.sdef"
for patch in "$here"/patches/*.patch; do git -C "$src" apply "$patch"; done
# Arbalete's name, identifier and icon in place of Chromium's. Its data folder follows its name
# (patches/12-app-Info-plist.patch).
name=${ARBALETE_BUNDLE_NAME:-Arbalete Dev}
sed -i '' -e "s/^PRODUCT_FULLNAME=.*/PRODUCT_FULLNAME=$name/" \
  -e "s/^PRODUCT_SHORTNAME=.*/PRODUCT_SHORTNAME=$name/" \
  -e "s/^MAC_BUNDLE_ID=.*/MAC_BUNDLE_ID=${ARBALETE_BUNDLE_ID:-io.github.amenophis.arbalete.dev}/" \
  "$src/chrome/app/theme/chromium/BRANDING"
icon=${ARBALETE_ICON:-app/resources/mac/arbalete-dev.icns}
[[ $icon = /* ]] || icon=$here/../$icon
cp "$icon" "$src/chrome/app/theme/chromium/mac/app.icns"

args=$(<"$here/args.gn")
if [ -n "${OFFICIAL:-}" ]; then
  args+=$'\nis_official_build = true'
  # A release build is optimized with the tag's profiles (PGO), Chrome's and V8's builtins',
  # which gclient fetches only when asked: as its hooks do, whatever the checkout's state.
  (cd "$work" &&
    python3 src/tools/update_pgo_profiles.py --target=mac-arm update \
      --gs-url-base=chromium-optimization-profiles/pgo_profiles >&2 &&
    python3 src/v8/tools/builtins-pgo/download_profiles.py download \
      --depot-tools src/third_party/depot_tools --check-v8-revision --quiet >&2)
fi
(cd "$src" && gn gen "$out" --args="$args" >&2 && autoninja -C "$out" chrome >&2)
echo "$src/$out/$name.app"
