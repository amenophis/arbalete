# Arbalete's engine on Chromium

Arbalete is moving from CEF to Chromium itself ([decision 0020](../docs/decisions/0020-chromium-fork-study.md)).
It keeps //chrome and its window, and lays its own interface over the column Chrome keeps for its
vertical tabs. There is no Chromium fork: a build fetches Chromium's release tag from upstream and
puts this folder into it. Until the release switches (step 5 of the decision), the app ships on CEF
and this engine is built beside it.

- `chromium-version`: the Chromium release tag the engine builds on.
- `arbalete/`: our C++ layer, copied to `src/arbalete` in the Chromium checkout.
  - `app.h`: the C interface between Chromium and the Rust app. `app/src/engine_chrome` is its Rust
    side.
  - `browser/arbalete_window.*`: Arbalete in Chrome's window. It loads the app, gives it each
    window's sidebar view, each popup window's bar view (Little Arbalete), Peek's page, the pages' changes and a DevTools
    session in each page, and runs what the app asks.
- `patches/`: the changes to Chromium's own files, kept as few as possible. The
  `EmbedderBrowserWindowFeatures` hooks are Chromium's extension point for embedders (01–03);
  `browser_view.cc` hides the toolbar (04); `multi_contents_view.cc` gives the active page its place
  in a split of up to four pages (05); `browser_web_contents_delegate.cc` and
  `chrome_content_browser_client.cc` show a link clicked with ⇧, and one from a pinned tab or a
  favorite to another site, in Peek (06, 07).
- `args.gn`: the build settings, with the proprietary codecs.
- `build.sh`: fetches the tag, applies the engine and builds `chrome`, named Arbalete: a
  development bundle, "Arbalete Dev" (`io.github.amenophis.arbalete.dev`), unless
  `ARBALETE_BUNDLE_ID`, `ARBALETE_BUNDLE_NAME` and `ARBALETE_ICON` name a release's, as for
  `mise run release`. Its Chromium profile is in a `Chromium` folder of the app's data folder,
  and a development bundle never uses the real keychain.
- `sign.sh`: signs the app built, as Arbalete's releases are signed today (decision 0006).

## The app as a library

Chromium links its own Rust standard library, so the app is loaded rather than linked: Cargo builds
it, with the native interface, as `libarbalete.dylib`, and Chromium opens it with the first window.
The `chrome` feature switches the app's engine (`app/src/lib.rs`); CEF stays the default, and
`main.rs` is still the app that ships.

```bash
mise run chrome   # target/release/libarbalete.dylib
```

Chromium looks for it in its framework's `Libraries`, or at `ARBALETE_LIBRARY`.

## Build Chromium

A checkout takes about 35 GB, and the first build about two hours on an M5; after that, a change in
`arbalete/` rebuilds in under a minute. `build.sh` keeps the checkout and gclient's cache in the
work directory, and fetches only the tag at depth 1, a few dependencies at a time:
googlesource's anonymous quota refuses more (HTTP 429). It uses depot_tools from the `PATH`, or
clones its own.

```bash
engine/build.sh ~/chromium
```

It prints the app's path, `~/chromium/src/out/Arbalete/Arbalete Dev.app`, and leaves the checkout
patched: after a change in `arbalete/`, run it again, or copy the folder and run
`autoninja -C out/Arbalete chrome` in `src`. `OFFICIAL=1` makes a release build: two to three hours
the first time, then about a minute and a half after a change in `arbalete/`, most of it linking.

## Run it

Always with a fresh profile, so it never touches a real browser's, and the mock keychain, so Chromium
never asks for the keychain:

```bash
ARBALETE_LIBRARY="$PWD/target/release/libarbalete.dylib" ARBALETE_DATA_DIR="$(mktemp -d)" \
  ~/chromium/src/out/Arbalete/Arbalete\ Dev.app/Contents/MacOS/Arbalete\ Dev \
  --use-mock-keychain --user-data-dir="$(mktemp -d)"
```

With `ARBALETE_DATA_DIR`, the app opens the Today tabs of the first Space of the session there.

## Sign it

The app's library goes in the framework before signing, as signing seals the framework:

```bash
cp target/release/libarbalete.dylib "<app>/Contents/Frameworks/<name> Framework.framework/Versions/Current/Libraries/"
engine/sign.sh "<app>" "Arbalete Release"
```

## Prebuilt

The private `amenophis/cef-builds` builds the engine on the maintainer's Mac, with `OFFICIAL=1`, and releases
the app, unsigned, in `amenophis/cef-codecs` as `chromium-<version>-engine.<tree>`: `<tree>` begins
`git rev-parse HEAD:engine`, the hash of the engine it was built from. Its `arbalete-engine` names the
commit to build.

## A new Chromium

Change `chromium-version` to the next tag and build. A patch that no longer applies is rebased in
the checkout, then saved again with `git diff` from `src`.
