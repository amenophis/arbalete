# 0020 — Building on Chromium directly instead of CEF

- Status: accepted. Arbalete moves from CEF to Chromium itself, by the migration in section 5. Decision
  0001 stays in force until the release switches (step 5).
- Date: 2026-12-07

## Context

Arbalete wants to follow every Chrome stable release, odd milestones included, within days. On CEF it cannot:

- Chrome ships a milestone every two weeks since M153 (stable 2026-09-08), announced on
  [2026-03-03](https://developer.chrome.com/blog/chrome-two-week-release). Extended stable still moves every
  eight weeks (152, 156, 160, 164: [Chrome](https://developer.chrome.com/blog/chrome-two-week-start),
  [Edge's schedule](https://learn.microsoft.com/DeployEdge/microsoft-edge-release-schedule)).
- CEF follows even milestones only since M152 ([chromiumembedded/cef#4114](https://github.com/chromiumembedded/cef/issues/4114)).
  There is no CEF 157 or 159, so Arbalete is a milestone behind Chrome half the time. A non-extended CEF
  milestone such as 158 also stops getting fixes once 159 ships.
- Electron is worse: it ships a major every eight weeks, on the extended milestones only (E45 = M156, E46 = M160:
  [releases.electronjs.org/schedule](https://releases.electronjs.org/schedule)).

A first study (2026-12-07) concluded that we should stay on CEF and follow CEF's builds rather than the `cef` crate. It put a
fork at "many months" of work with 4–8 h builds. This ADR looks at the fork in depth: how other browsers do
it, how Arbalete would plug into Chromium, what it costs to build and keep up, and a spike that would prove
or kill the idea in a week.

Two numbers frame it. Arbalete's whole app, about 25,000 lines of Rust in `app/src` (14,000 more in
`crates/arbalete-core`) and 24,000 lines of Swift in `app/macos`, was written in about six weeks
(decision 0001 is dated 2026-10-23). And since 2026-11-06 we already build a Chromium-sized product from source
on the maintainer's Mac: CEF with codecs, in the private `amenophis/cef-builds`.

## 1. How others do it

| Browser | How it changes Chromium | Size of the change | First release on each milestone vs Chrome stable | Team |
|---|---|---|---|---|
| **Brave** | `src/brave` code and subclasses of //chrome, `chromium_src/` overrides, `patches/*.patch`, regex rewrites ("Plaster") | 1,584 patches (46,727 lines), 1,982 `chromium_src` files, 1,205 rewrites | **−6 to +1 days**, every milestone (151–159) | one engineer on the upgrades, 2–4 helpers |
| **Edge** | internal fork, heavy upstreaming (3,000+ commits upstream by 2020) | not public | ~+2 days, every milestone since Edge 152 | large, not public |
| **Arc** (behaviour only) | Swift app on a Chromium fork and an in-house layer, "ADK" | not public | ~+2 days, every milestone (156 on 10-22) | company of ~100; shuts down 2026-12-22 |
| **ungoogled-chromium** | `patches/series` over a Chromium tarball | 110 patches, 24,352 lines | **+1 to +5 days** (Linux, 151–158) | 3–5 regular contributors |
| ungoogled-chromium-**macos** | the above + 24 patches, built on GitHub Actions | 134 patches | +5 to +13 days, **skipped 151 and 153**, no 158 build after 20 days | 1–2 people |
| **Helium** | patch series on ungoogled-chromium | 429 patches, 85,739 lines | ~+1 day (151–158), macOS included | 2 maintainers |
| **Thorium** | 249 whole files copied over the tree, ~165 patches | | **every other milestone**, ~+2 days (150, 151, 152, 154, 156, 158) | 1 person |
| **Opera** | internal | not public | every other milestone, ~3 weeks late (155, 157) | large |
| **Vivaldi** | C++ back end + its own React UI over Chromium | not public | **extended milestones only**: 8.3 on 156 while Chrome is on 159 | ~50 (estimate) |
| Cromite / Supermium | patch series | | 5 and 9 milestones behind | 1 person each |
| *CEF (today)* | *CEF's own layer and patches, our 10 patches on top* | *10 patches, 664 changed lines* | *even milestones only, ~+0–3 days after stable* | |

Sources: brave-core counted at commit `cec07fe` (2026-12-07, Chromium 159.0.8154.59);
[brave-core docs/patching_and_chromium_src.md](https://github.com/brave/brave-core/blob/master/docs/patching_and_chromium_src.md),
[docs/chromium_version_upgrade.md](https://github.com/brave/brave-core/blob/master/docs/chromium_version_upgrade.md),
[docs/plaster.md](https://github.com/brave/brave-core/blob/master/docs/plaster.md),
[brave-browser releases](https://github.com/brave/brave-browser/releases),
[Brave release schedule](https://github.com/brave/brave-browser/wiki/Brave-Release-Schedule);
[ungoogled-chromium](https://github.com/ungoogled-software/ungoogled-chromium),
[ungoogled-chromium-macos](https://github.com/ungoogled-software/ungoogled-chromium-macos),
[Helium](https://github.com/imputnet/helium), [Thorium](https://github.com/Alex313031/thorium),
[Vivaldi](https://vivaldi.com/blog/desktop/), [Edge](https://blogs.windows.com/msedgedev/2026/06/11/faster-updates-enterprise-friendly-schedule-the-new-microsoft-edge-release-cycle/),
[The Register on Arc and ADK](https://www.theregister.com/a/5305114). The Arc, Opera and Vivaldi team sizes and
the Arc and Opera dates come from third-party aggregators, so treat them as estimates.

What they teach:

- **Brave's mechanism is the reference.** Its own doc ranks the options from best to worst:
  1. New code in `src/brave`, subclassing //chrome classes where a factory allows it.
  2. A `chromium_src/` override. Brave's directory comes first on the include path, so
     `#include "chrome/browser/profiles/profile.h"` finds Brave's file. That file renames an upstream symbol
     with `#define`, includes the original and wraps it. A `.cc` override is compiled in place of the original.
  3. A patch, kept as small as possible because patches conflict.
- **Brave's upgrade is a pipeline, not an event.** Each milestone gets a pull request opened against dev or canary
  about five weeks before Chrome stable and merged two to three weeks before it. Since the two-week cycle
  there are two or three open at once. The 158 → 159 PR (brave/brave-core#41074) was open 21 days with 248
  commits touching 1,622 files, 184 of the commits by one engineer. Brave then ships during Chrome's early-stable
  window, so it usually releases *before* Chrome's full stable.
- **Small teams keep up when the patch set is small and the rebase starts early.** ungoogled-chromium (110
  patches) and Helium release a day or two after stable on every milestone. Teams that rebase only once
  stable is out, or that build on hosted CI, slip and skip milestones: ungoogled-chromium-macos, Thorium,
  Cromite.
- **Nobody replaces the browser layer.** Brave, Edge, Opera, Thorium and ungoogled keep //chrome and its UI and
  change it. Vivaldi and Arc keep //chrome too and draw their own interface over it. No one runs a
  content-only embedder; that is what CEF and Electron are.

## 2. Architecture for Arbalete

### Three ways to plug in

| | What it is | Extensions | Work | Verdict |
|---|---|---|---|---|
| **A. A content-shell-style embedder** on `//content` | Our own browser layer, like CEF Alloy or Electron | We would rebuild what CEF Alloy lacks: no gain | Rewriting CEF | **Rejected** |
| **B. Keep //chrome, replace `BrowserWindow`** with our own window class, no Views | //chrome's `Browser` and `TabStripModel`, our Cocoa window | Native | `BrowserWindow` has 71 pure virtual methods plus 31 in `BrowserWindowInterface` (main, Chromium 161), and **~478 files in `chrome/browser` call `BrowserView::GetBrowserViewForBrowser`**: bubbles, prompts, popups, find bar and downloads assume Views | **Too big a surface** for one person |
| **C. Keep //chrome and its Views `BrowserView`, remove its tab strip and toolbar, and put our native shell inside its window** | Chrome's window and page area, our SwiftUI/AppKit sidebar, bars and overlays as `NSView`s beside and above them | Native, including action popups and the permission and install prompts, which anchor to `BrowserView` | A handful of patches and an `arbalete/` directory, the way Brave works | **Proposed for the spike** |

Option C turns decision 0002 around: today the Swift window owns the page containers and CEF draws a page into
each. With C, Chrome's `NSWindow` (Views' `NativeWidgetMac`) owns the page area, and the native shell attaches
to it. Each tab's page is still an `NSView` (`WebContents::GetNativeView`), so overlays such as the Command Bar
and Peek stay native views above it. If the spike shows that Chrome's window cannot host the sidebar cleanly,
the fallback is B limited to one window class. Its cost is the 478 files above.

### Where Rust and Swift go

- `crates/arbalete-core` (the model, persistence, imports, Boosts, Easels) does not change. It is built by Cargo as
  a dynamic library that the C++ layer loads. Chromium links its own Rust standard library, so a static library
  of ours would bring a second one (found by the spike). Chromium's GN builds Rust and supports `cxx`, but its
  own Rust needs every crate vendored through its tooling, which is not worth it for us.
- `app/macos` (SwiftUI/AppKit) is built by `swiftc` as a framework that Chrome's framework loads. The UI keeps
  its JSON state and commands (decision 0003).
- `app/src` (Rust driving CEF) is the part that moves. It uses about 45 CEF handler and callback types (load,
  life span, display, download, permission, context menu, find, request, cookies, print, render) and
  29 calls into the DevTools protocol. On //chrome these become a small C++ layer in `src/arbalete/`:
  - observers on `TabStripModel`, `WebContentsObserver`, `DownloadManager`;
  - factory hooks: Chrome lets the UI layer provide `PermissionPrompt::Create` and the desktop media picker
    factory;
  - a narrow C interface that the Rust app calls, the way it calls CEF today.

  The DevTools-protocol code ports almost as is: `content::DevToolsAgentHost` with a trusted client speaks
  the same protocol as CEF's `send_dev_tools_message`.

### How each feature maps

| Feature | Today on CEF | On //chrome |
|---|---|---|
| Tabs, Spaces, pinned tabs, folders | Rust model; CEF browsers created and closed by the app | Rust model stays. Live tabs are `WebContents` in the window's `TabStripModel`; unloaded tabs become Chrome's discarded tabs (decision 0004), so extensions see them. |
| Split View | native containers (0002) | Chrome's own split tabs in the `TabStripModel`, or our containers holding two `WebContents` views |
| Sidebar, Command Bar, Peek, Little Arbalete | SwiftUI windows and views | the same, inside Chrome's window. Little Arbalete becomes a `Browser` of type popup. |
| Boosts (0010) | CSS and JS through `Page.addScriptToEvaluateOnNewDocument` and isolated worlds | unchanged through `DevToolsAgentHost`. Later, Chrome's user-script machinery. |
| Easels (0009) | `Page.captureScreenshot`, a page cut to a capture | unchanged |
| Extensions (0001, 0008, 0011, 0018) | Alloy, a shim for `tabs`/`windows`, `extensions-over-devtools.patch`, `silent-webstore-install.patch`, a Chrome-style window for permission prompts | **Native**: `chrome.tabs`/`windows` read the real tab strip, action popups and prompts are Chrome's, and Web Store installs, native messaging and incognito work. `extension-shim.js`, the helper logic and three CEF patches go away. |
| Media players, picture in picture (0014) | page APIs through DevTools, `alloy-document-picture-in-picture.patch` | DevTools code unchanged; PiP and Document PiP native; Chrome's media session service available |
| Downloads | CEF download handler, `downloads-outlive-their-page.patch` | `DownloadManager` and Chrome's download core; our UI on `DownloadItem` observers; patch gone |
| Permissions, screen sharing | CEF permission handler, `alloy-display-capture.patch` | Chrome's `PermissionRequestManager` with our prompt as `PermissionPrompt`; Chrome's desktop media picker factory; patch gone |
| Password and cookie import (0012, 0015) | written through CEF's cookie manager and Chromium's password store; `keychain-name.patch` | the same stores, reached directly; the keychain name is a branding setting |
| AppleScript (0017) | our dictionary, served from Swift | unchanged; Chrome's own AppleScript support is excluded |
| DevTools | CEF's DevTools browser in our container | Chrome's `DevToolsWindow`, docked natively |
| Chromium pages, print preview (0019) | `alloy-webui.patch`; printing through a PDF | native WebUI pages and Chrome's print preview |
| Branding, user agent | `user-agent-brand.patch` | `BRANDING` file and brand list (patches like Brave's) |
| Codecs, Widevine | `proprietary_codecs=true ffmpeg_branding=Chrome`; no Widevine | the same flags and the same licensing question (below) |

### What we gain

- Real Chrome extensions, with no compatibility layer. That is the requirement behind decision 0001, met without the
  shim, the helper logic, three CEF patches or the window kept for permission prompts.
- Every milestone, odd ones included, and same-week security fixes on any milestone.
- Chrome features for free: print preview, WebUI pages, PiP, translate (subject to Google's keys), Chrome's
  split tabs and tab discarding.
- //chrome runs on Linux and Windows too (decision 0003's later platforms).
- We no longer depend on CEF's maintainers, on the `cef` crate's bindings or on Alloy's gaps.

### What we lose

- **A stable API.** CEF's C API is versioned and frozen per branch. //chrome's internals change every two
  weeks, and every one of our hooks into them is ours to keep compiling.
- **A cheap development setup.** Today a contributor downloads CEF and runs `cargo build`. With a fork, the
  engine and our C++ layer form a prebuilt framework that we publish per milestone, as cef-builds does now. Changing the C++ layer needs a
  full checkout (~100 GB).
- **The port itself.** It means rewriting the CEF-driving half of `app/src`, adapting the window and container code
  in `app/macos` (`MainWindow.swift`, `Panes.swift`), and removing Chrome's Google-specific UI (sign-in, sync promos,
  New Tab page). Removing that UI is most of ungoogled-chromium's 110 patches.
- **Simplicity.** Chrome's UI assumptions sit under ours, and fighting them is the risk that grows with time.

## 3. Build and release infrastructure

### Measured and cited

| | Number | Source |
|---|---|---|
| Maintainer's Mac | Apple M5, 10 cores, 32 GB RAM, 489 GB free of 926 GB | measured 2026-12-07 |
| **Official CEF build on that Mac** (`is_official_build=true proprietary_codecs=true symbol_level=0`, arm64, sync of a point release included) | **2 h 40** | cef-builds run of 2026-12-04, CEF 156.0.31 |
| Rebuild after a patch change, same checkout | 8–32 min | cef-builds runs 2026-11-13 to 12-04 |
| cef-builds work directory | 35 GB readable, ~100 GB with the Chromium checkout | `du`, memory notes |
| Full `chrome` build, other Apple Silicon (2023) | 1 h 06 (M2 Ultra) to 1 h 30 (M2 Max), non-official | [Medium posts](https://medium.com/@solomonkinard/chromium-compile-time-on-m2-max-291cb154000a) (snippets only) |
| Vivaldi's Mac builders after ccache broke with M142 | "90+ minutes", local Siso at least twice as slow as ccache | [chromium-dev](https://groups.google.com/a/chromium.org/g/chromium-dev/c/lu56ZTI8Kng) |
| Disk, RAM | ≥100 GB free, >16 GB RAM recommended; a checkout without history is far smaller than one with it | [Linux build instructions](https://chromium.googlesource.com/chromium/src/+/HEAD/docs/linux/build_instructions.md); Mac page gives none |

A CEF build compiles most of //chrome/browser already, since Alloy reuses Chrome's components. The `chrome` target is
therefore of the same order: about **2.5–3.5 h for an official build on the M5**, and well under an hour for a
non-official build of a change to our layer. That is an estimate from our own measurement, not a measurement of
`chrome`. The first study's 4–8 h was pessimistic for this Mac.

### Where to build

- **The maintainer's Mac** can do it, and already does for CEF. A two-week cycle means building the
  next milestone's beta while shipping the current stable: two checkouts, ~200 GB, which fits. Each major
  takes one or two full builds (2.5–3.5 h each). Chrome's weekly security respins take another full build each,
  as a point release moves files everywhere. That is roughly 6–10 h of build time a week, during which the Mac is busy.
- **GitHub-hosted runners** cannot: 14 GB of SSD, 6 h per job
  ([runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners),
  [limits](https://docs.github.com/en/actions/reference/limits)). ungoogled-chromium-macos gets around this
  by chaining 20 jobs of 5 h that hand the build on as artifacts, and it is the slowest of the forks above.
- **Paid Mac runners**: Depot's M2 runners (8 CPUs, 24 GB, 400 GB, $0.08/min,
  [Depot](https://depot.dev/docs/github-actions/runner-types)) sponsor ungoogled-chromium-macos. At ~4 h a build and
  ~6 builds a month that is ~$115/month (estimate). EC2 Mac (mac-m4.metal, $1.23/h) has a 24 h minimum per host
  ([AWS](https://aws.amazon.com/ec2/instance-types/mac/faqs/)), about $30 per build day.
- **Remote execution**: Chromium's public RBE does not do Mac builds, and reclient is gone in favour of Siso
  ([mac build instructions](https://chromium.googlesource.com/chromium/src/+/main/docs/mac_build_instructions.md),
  [Siso PSA](https://groups.google.com/a/chromium.org/g/chromium-packagers/c/QJUVEbOnB0Y)). Brave uses Siso
  with EngFlow, cross-compiling its Mac builds on Linux workers (EngFlow claims 2 h → 15 min,
  [case study](https://engflow.com/caseStudies/brave)). Electron runs its own RBE, for its maintainers only.
  None of this is needed to start; it becomes worth pricing if the Mac turns out to be the bottleneck.

### Signing, codecs, Widevine

- **Signing**: Chrome's `chrome/installer/mac/signing` (`sign_chrome.py`) signs the app, the framework and the
  Renderer, GPU and Alerts helpers with their entitlements, and can notarize. It refuses a self-signed identity
  because of library validation ([README](https://chromium.googlesource.com/chromium/src/+/main/chrome/installer/mac/signing/README.md)).
  Our self-signed releases (decision 0006) would need its entitlements adapted, or the Developer ID that is
  already deferred.
- **Codecs**: no change. We would use the same build flags as `cef-builds`, with the same open question to Via LA about
  H.264 and AAC licensing (the first 100,000 units a year are royalty-free,
  [Via LA](https://www.via-la.com/licensing-2/avc-h-264/avc-h-264-license-fees)). Decoding through
  VideoToolbox instead of FFmpeg works for H.264 but not yet for AAC ([cef#3559](https://github.com/chromiumembedded/cef/issues/3559)).
- **Widevine**: no change either. It needs an agreement with Google and VMP signing through castLabs' commercial
  programme for a custom build ([castLabs EVS](https://github.com/castlabs/electron-releases/wiki/EVS)). A fork
  neither helps nor hurts.

## 4. Ongoing cost

Our footprint, if the spike confirms option C, is an estimate:

- an `arbalete/` directory of new C++ (the window integration, observers, prompt factories, the C interface to
  Rust), compiled against perhaps 100–150 //chrome headers;
- 30–60 patches: branding, removing Google UI, hiding the tab strip and toolbar, and hooks where no factory
  exists. That is 2–4% of Brave's footprint and about half of ungoogled-chromium's.

Per milestone, with AI agents doing the conflict resolution and compile fixes:

| Step | Estimate |
|---|---|
| Rebase the patches onto the new branch (`git apply --3way`, a few conflicts) | 1–3 h |
| Fix our layer for //chrome API changes | 2–6 h |
| Builds: one or two full builds plus incremental ones (machine time) | 3–7 h |
| Test the acceptance list (extensions, media, imports, AppleScript) | 2–3 h |
| **Human time per milestone** | **~1–1.5 days** |

At 26 milestones a year that is **~30–40 days a year, about 15% of one full-time maintainer**. On top of that come
Chrome's weekly point releases: a rebuild each, a few minutes of human time when nothing conflicts. CEF today
costs one rebase every four weeks against a frozen API, roughly a few hours per milestone. The fork costs about five
times more each year. Brave spends roughly one dedicated engineer on a footprint 25–50 times ours. Scaled
down, that is consistent with the estimate.

Before any of that comes the one-time port: the spike (one week), then the CEF-driving half of `app/src` and the
window code, then removing Google UI. Given that the whole app took about six weeks, this is **about two to three
months** of focused work. That is shorter than the first study's "many months", but it is a feature freeze for that time.

## Decision

Arbalete is built on Chromium itself, keeping //chrome and its window (option C), with our sidebar, bars and
overlays inside it. The spike (section 7) met every go criterion.

- **Where the code lives**: the C++ layer (`arbalete/` in the spike) and the patches go in this repository,
  under `engine/`. There is no public Chromium fork: the build fetches Chromium from upstream by release tag
  and applies them.
- **Where it builds**: on the maintainer's Mac, in the private `amenophis/cef-builds` beside CEF, on the same
  runner, with releases in the public `amenophis/cef-codecs`. Both keep their names until CEF goes. It syncs one release tag at depth 1, a few dependencies at a time, with a gclient cache (section 7).
- **Rust and Swift** are built by Cargo and `swiftc` as dynamic libraries that the C++ layer loads, as in the
  spike, rather than linked into Chromium's build.
- **The pace**: the next milestone's rebase starts at Chrome's beta, so each stable ships within days.

## 5. Migration path

The engine cannot be swapped feature by feature: one process runs either CEF or //chrome. The migration can still be
staged so that the CEF build keeps shipping until the new one matches it:

1. **Spike** (one week, below). It decides go or no-go. Done: go.
2. **The spike's gaps**, before the port starts, since any of them could change its plan:
   - sign a `chrome` build with our self-signed identity (decision 0006). Chrome's signing script refuses one,
     because of library validation. If no way around it holds, the Developer ID comes first;
   - remove Chrome's Google UI (sign-in, sync, the Google New Tab page) and count the patches it takes;
   - several windows, each with its sidebar;
   - typing in the Command Bar: keyboard focus moving between our views and the page.

   Done on 2026-12-07 (section 8): all four hold with no new patch, and the Developer ID does not come first.
3. **Engine boundary in the Rust app, still on CEF**: the calls `app/src` makes to CEF go behind one narrow
   interface, the same one `src/arbalete/` will implement. The work happens only after a go, because on its own
   it is abstraction without a purpose.
4. **//chrome engine behind a build switch**, feature by feature from the table above, each one checked against the
   same acceptance list. Extensions come first, since they are the reason for the move.
5. **Switch the release** once the //chrome build passes the acceptance list. Then remove the CEF engine, the
   extension shim, the `cef` crate and cef-builds' CEF patches.

### The spike

This needs the maintainer's yes first: about 150 GB of disk, a checkout of 1–3 h, and 2.5–3.5 h for the first build.

| Day | Goal |
|---|---|
| 1 | Check out Chromium 159 stable without history, build `chrome` (non-official, `symbol_level=0`). Record time, disk and peak RAM. |
| 2–3 | Create `src/arbalete/` and at most 10 patches. Hide the tab strip and toolbar. In Chrome's window, show a SwiftUI sidebar (a prebuilt Swift framework) listing the window's `TabStripModel` tabs; clicking one activates it, and a button opens a tab. Link `arbalete-core` as a static library and restore a session's tabs from it. |
| 4 | Install uBlock Origin Lite, Bitwarden and 1Password from the Web Store. Open their action popups from a button in our sidebar. Check that `chrome.tabs.query` and `tabs.create` work with no shim, and that a Command Bar overlay shows above the page. |
| 5 | Rebase the spike onto the next milestone (160 beta). Record the human hours and the build time. |

**Go** if all of these hold:

- days 2–4 work with **at most ~15 upstream files patched**;
- the rebase to 160 takes **at most half a day of human time**, plus one full build;
- an incremental rebuild after a change in `src/arbalete/` takes **under 5 minutes**;
- a full build on the M5 takes **under 4 h**.

**No-go** if any of these hold:

- the sidebar or overlays need wide changes to Views' Mac internals (`NativeWidgetMac`, `BridgedContentView`);
- extension popups or prompts only work with Chrome's toolbar visible;
- the rebase takes more than a day.

## 6. Verdict

- **Lag behind Chrome stable**: on a fork with the rebase started at Chrome's beta, the realistic lag is **+2 to +7 days on every
  milestone**, with security fixes within a day or two. On CEF it is +0–3 days on even milestones, and a milestone
  behind half the time. The forks that kept this pace (ungoogled-chromium, Helium) rebase early and keep a small
  patch set. Those that did not (ungoogled-chromium-macos, Thorium) skip milestones.
- **Cost**: two to three months of porting, then about 15% of the maintainer's time and 6–10 h a week of the
  Mac's build time, against a few hours a month on CEF.
- **Gain**: real Chrome extensions and Chrome features with no compatibility layer, which was the need behind
  decision 0001. Being on every milestone is a smaller gain than the extensions.
- **Risks**:
  - falling behind for good if the maintainer is away for a few weeks, since milestones do not wait;
  - Chrome's UI assumptions fighting a distinctive interface;
  - library validation forcing a Developer ID;
  - the Mac becoming the bottleneck, with paid runners or remote execution as the way out.

**Proposal** (before the spike): keep CEF (decision 0001 holds) and run the one-week spike once the maintainer agrees to the disk and
build time. Decide on its go and no-go criteria. If it says go, this ADR is rewritten as the decision with
the migration above. If it says no-go, it is closed as rejected with the spike's numbers, and the CEF update
policy from the first study stands.

## 7. Spike results (2026-12-07)

The spike ran in one day instead of a week. Its code is on the branch `spike/chromium-fork`, under
`spike/chromium/`, and is not meant to be merged: an `arbalete/` C++ directory, four patches, the SwiftUI
sidebar and a Rust bridge to `arbalete-core`.

### What was built

- **Chromium 159.0.8154.59**, checked out without history and built as `chrome` (non-official,
  `symbol_level=0`, proprietary codecs).
- **The hook**: Chromium already has an extension point for embedders, `EmbedderBrowserWindowFeatures`. Its
  `Init`, `InitPostBrowserViewConstruction` and `TearDown` methods are empty and commented "Embedder
  implementation goes here". Three of the four patches fill them in and add our files to their `BUILD.gn`. The
  fourth makes `BrowserView::IsToolbarVisible()` return false.
- **The sidebar**: the spike turns on Chrome's vertical tabs, which keeps a column at the window's left, and
  lays the SwiftUI sidebar over that column. The sidebar is an `NSView` beside Views' content view. It lists
  the tabs from `TabStripModel`, switches tabs, opens new ones and shows a button per extension action.
- **Rust and Swift are loaded with `dlopen`, not linked.** Chromium links its own Rust standard library, so a
  Rust static library of ours would bring a second one. `arbalete-core` is built by Cargo as a dynamic library
  and the sidebar by `swiftc`. The spike restores a session's tabs from `arbalete-core` this way.

### Results against the criteria

| Criterion | Target | Measured | |
|---|---|---|---|
| Upstream files patched | ≤ ~15 | **4 files, 19 changed lines** | go |
| Rebase onto the next milestone | ≤ half a day + one build | **159 → 160.0.8195.7: 4 of 4 patches applied cleanly, 0 conflicts, 0 changes to our layer.** Sync 8.5 min, then one build. | go |
| Incremental build after a change in `arbalete/` | < 5 min | **19–32 s** (`.mm` file 19–22 s, `browser_view.cc` 32 s) | go |
| Full build on the M5 | < 4 h | **1 h 48** for 160 alone (6,466 s; 16.4 CPU-hours; peak RSS 4.8 GB). 159 took 2 h 28 while a cef-builds run shared the Mac. | go |
| Sidebar and overlays without wide Views/`NativeWidgetMac` changes | | **None needed** (two pitfalls below, both solved in our own code) | go |
| Extension popups and prompts without Chrome's toolbar | | **Work with the toolbar hidden** | go |

Other numbers: checkout 7 min 22 s plus 42 s of hooks, 33 GB; output directory 7–8 GB per build; build
memory stayed under 5 GB, so the 32 GB Mac never swapped when building alone.

### What works

- **Extensions, with no shim.** uBlock Origin Lite and Bitwarden install from the Chrome Web Store with
  Chrome's own prompts and no patch. Their action popups open from the sidebar's buttons: Bitwarden's popup
  shows in full beside the sidebar. A test extension confirms that `chrome.tabs.query` (active tab, tabs of
  the window), `chrome.windows.getCurrent` and `chrome.tabs.create` all return the real window's state from
  the popup and from the service worker. A tab created by the extension appears in the sidebar at once.
- **The Command Bar overlay**: a SwiftUI text field shows above the page, centred on it.
- **Session restore** from `arbalete-core` through the dynamic library.
- 1Password was not tested: the maintainer does not use it.

### Pitfalls found

- **Views only anchors bubbles by a corner.** `ExtensionPopup` crashes (a `CHECK` in
  `bubble_dialog_delegate_view.cc`) with any other arrow. The spike anchors popups to an empty view at the
  sidebar's right edge, level with its action buttons.
- **The empty vertical tab strip is a window-drag area.** `BridgedContentView`'s `hitTest:` returns `nil` for
  it, so clicks never reached a sidebar placed inside the content view. Placing the sidebar beside the content
  view, just below the window buttons, fixes it.
- **googlesource rate-limits anonymous syncs** (HTTP 429, "Short term server-time rate limit exceeded"), and
  `gclient sync --revision` on a shallow checkout fetched without limit and hung. Fetching only the release tag
  at depth 1, syncing three dependencies at a time with retries, and a gclient `cache_dir` avoid both.
  cef-builds should do the same.
- **A keychain prompt** on first launch, as Chrome asks for its "Safe Storage" key; `--use-mock-keychain`
  avoids it in tests.
- **One Mac for two big builds** swaps: running the spike's build next to a cef-builds run cost about 40 min.

### Not covered

The spike did not remove Chrome's Google UI, build an official signed app, open more than one window, test
typing in the Command Bar, or try the other features of section 2. Those are the porting work estimated in
section 4. Nothing in the spike changes that estimate, except that the rebase and build costs look like its
lower end.

### Verdict

**Go.** Every go criterion holds and no no-go criterion was hit. The extension story, the main reason for the
move, works natively. The maintainer accepted the move on 2026-12-07 (see "Decision" above).

## 8. The spike's gaps (2026-12-07)

Step 2 of the migration, on the spike's 160.0.8195.7 build. The code is on the same local branch,
`spike/chromium-fork`. **All four gaps close with no new upstream patch**: the spike still patches 4 files,
and our own layer grew by about 150 lines. Each copy ran hidden, on a scratch profile with the mock keychain,
and `ARBALETE_SPIKE_SELFTEST` drove it: no click, no prompt.

### Signing

The app was signed with a self-signed identity of the same kind as "Arbalete Release" (decision 0006): every
dylib, helper and executable first, then the framework, then the app. Three ways, measured:

| How | Result |
|---|---|
| **As our releases today**: `codesign --force -s`, no hardened runtime, no entitlements | **Launches and renders.** Pages load, JavaScript and WebAssembly run in the renderer, the spike's Rust and Swift libraries load. |
| Hardened runtime, Chrome's entitlements (`allow-jit` for the Renderer and GPU helpers) and `com.apple.security.cs.disable-library-validation` on every executable | **Launches and renders** as well. |
| Chrome's own options (`runtime,library,kill,restrict`, as `sign_chrome.py` does), or the hardened runtime without `disable-library-validation` | **Does not start.** dyld refuses Chrome's own `libaperitif.dylib`: "different Team IDs", since a self-signed identity has none. `restrict` alone also forbids its `@executable_path` load in this non-official build. |

- **The Developer ID does not come first.** Arbalete keeps signing as it does today, with a small script of its
  own instead of `sign_chrome.py` (the spike's `signing/sign.sh`, under 60 lines). Signing takes about 2 s.
- The designated requirement is the bundle identifier plus the certificate, as today, so macOS permissions and
  the keychain item survive updates.
- The hardened runtime only matters for notarization, which needs the Developer ID anyway. Chrome's script then
  works as it is.
- Not tested: the real keychain (Chrome's "Safe Storage" item, like CEF's today), an official build
  (`is_official_build`), and Gatekeeper on a downloaded disk image, which behaves as today.

### Google UI

What Chrome still shows in the spike's window:

- **The Google New Tab page**: the Google logo, a search box with voice and Lens, Gmail, Images, the apps grid,
  "Customize Chromium".
- **chrome://settings**: "You and Google" and "Google services".
- **Google as the search engine**, so the page menu offers "Search Google for…" and Lens.

Already gone, because Arbalete hides Chrome's toolbar and tab strip: the avatar and sign-in button, the app
menu with its sync promos, the omnibox with Lens, AI Mode and Gemini, and the feature promos anchored to them.
The "Google API keys are missing" bar never showed; ungoogled-chromium's GN args (`google_api_key=""` and the
client ID and secret) turn it off with no patch.

| What | How | Patches |
|---|---|---|
| Google New Tab page | `NewTabPageLocationOverride` pref, set from our layer: new tabs open our page (`about:blank` in the spike) | 0, measured |
| Sign-in, sync, sign-in interception on Google sites | `SigninAllowed` pref set to false, from our layer | 0, measured |
| "Search Google for…", Lens in the page menu | the default search engine, set through `TemplateURLService` from our layer | 0, not measured |
| "You and Google" in settings | Arbalete has its own settings; keep `chrome://settings` out of reach, or patch the page | 0–1 |
| Anything left in the macOS menu bar or in bubbles | found during the port | 0–2 |

**Estimate: 0 to 3 patches**, against about 17 of ungoogled-chromium's 110 that touch Google's visible UI
(judged by their names). Most of their work is elsewhere.

One new item for the port: //chrome's background services that talk to Google (Safe Browsing, field trials,
the component updater, optimization hints). CEF leaves most of them out. Which ones to keep is a privacy
choice, not UI, and is not counted here.

### Several windows

The self-test opens a second window (`chrome::NewEmptyWindow`). It gets its own sidebar listing its own
tabs, while the first keeps its own. The probe extension's popup, opened from the second window's sidebar,
hangs in that window; `chrome.windows.getCurrent` and `chrome.tabs.query` return that window and its tabs, and
`tabs.create` adds the tab there. The second window's Command Bar takes typing too. No change was needed
beyond keeping one sidebar per window, which the spike already did.

### Typing in the Command Bar

- **Pitfall**: an overlay inside Views' content view never gets clicks. Over the page,
  `BridgedContentView`'s `hitTest:` returns the content view itself. The Command Bar goes beside the content
  view, like the sidebar.
- Showing the bar focuses its SwiftUI field (`@FocusState`); typed text arrives in it. Return loads the text in
  the active tab, and Escape (`onExitCommand`) closes the bar. Either way, focus goes back to the page through
  `makeFirstResponder:` on the content view and `WebContents::Focus()`. The page's text field then received
  every key typed after the bar closed (`abc`, then `d`), and the bar every key typed while open.
- **Pitfall**: SwiftUI moves the focus on the next turn of the run loop. Keys sent in the same turn as the
  shortcut that opens the bar went to the page. The real Command Bar should take the focus at once
  (`makeFirstResponder:` on its field) so that fast typing after the shortcut is not lost.
- The keys went through the window's `sendEvent:`, as AppKit delivers real ones, in a hidden copy. A real click
  in the field and a real keyboard in the front window are left for the port's first manual check.

### What changes in the plan

- The Developer ID stays deferred: it is no longer a risk to the move (section 6).
- Removing Google's UI is a few prefs and at most a few patches, not a porting task of its own (section 4).
- The background services that talk to Google are a new item for the port.

## 9. The engine boundary (step 3)

Step 3 puts every call `app/src` makes to CEF behind one interface, while the app still ships on CEF. This
section is the interface's shape, as built.

### What uses CEF today

Measured on `main` at f874270:

- **Handlers**: 59 CEF objects the app implements (`wrap_*!`), besides 37 tasks. Nine clients, one per kind of
  page: tabs (Little Arbalete, its popups, Peek and Easels use it too), the developer tools, Picture in Picture,
  extension popups, the extensions' bridge, the password import page, Chromium's pages' windows, the
  permission window and the windows Chromium opens by itself. Under them: life span (5), display (5), load (5),
  render (2), keyboard, focus, request, download, context menu, find and permission handlers, 9 DevTools
  observers, the request context handler, a cookie visitor, setter and flush, 2 URL request clients, PDF
  printing, an image download, a navigation entry visitor, 4 Views delegates, the app and the browser process
  handler.
- **Calls**: about 50 methods of `Browser`, `BrowserHost` and `Frame` (`send_dev_tools_message` 29 times,
  `close_browser`, `main_frame`, `was_hidden`, `find`…), 7 places that create a browser, the profiles'
  `RequestContext` (content settings, cookies, color scheme), `CefString` (160 uses), `Rect` and `Size` (126),
  `post_task` and `ThreadId` (39).
- **Spread**: `shell.rs` imports `cef::*` and every `shell/` module imports `super::*`, so CEF's types reach
  38 files; 136 functions take a `Browser` or a `Frame`.

### The shape

1. **One module, `app/src/engine/`, is the only code that names `cef`** (CEF's helper process,
   `app/src/engine/helper.rs`, is part of it). No trait: the //chrome engine of step 4 is a second module with the
   same functions, chosen by a build switch (CONTRIBUTING, rule 2). Once `shell` stops importing `cef::*`, the
   compiler finds every leak.
2. **Handles, not CEF objects.** A page is `engine::Page`, a `Copy` id: CEF's browser identifier today, the
   tab's `WebContents` id on //chrome. A profile is core's `ProfileId`, and its web data an opaque `engine::Context`. A request
   answered later (a site's permission, a sign-in, a download) is an engine value the app keeps and answers
   (`PromptRequest`, `Auth`, `DownloadControl`). The engine keeps the CEF browsers in a map by id. Ids, strings, numbers and rectangles cross a C interface as they are, which the
   //chrome layer needs (section 2: it loads the Rust app as a dynamic library).
3. **The app calls the engine** through `Page`'s methods (load, reload, back and forward, stop, focus, hide and
   show, mute, zoom, find, run a script, a DevTools message and its answers, print to PDF, download, its
   history, close, its native view) and the module's functions: create a page, the profiles (create, content
   settings, cookies, color scheme), fetch a URL (GitHub search, search suggestions), post a closure now or
   after a delay (the 37 task types become closures), and start, run and quit.
4. **The engine calls the app**: every CEF handler moves into the engine and becomes a translation. CEF's
   arguments become plain types, and the handler's body, unchanged, becomes a function of `shell` that the
   engine calls (`title_changed(page, title)`, `before_popup(opener, request) -> Popup`…). Answers
   are return values: whether a key or a navigation is taken, where a popup opens, a download's path, the
   context menu's items. A page's kind (`PageKind`), given when it is created, picks the handlers it gets: the same clients
   as today, so where the app installs no handler CEF's default stays, and behavior does not change.
5. **What goes with CEF**: the Views windows for Chromium's pages and the permission prompts
   (`ChromeWindow`), the page drawn nowhere the extensions' DevTools sessions run in, and the patched CEF's
   silent Web Store install are the CEF engine's own way to give what //chrome has natively: they live in the
   engine. The extensions' shim (`extensions.rs` and `extension-shim.js`) stays in the app for now: it only
   talks DevTools messages through `Page`, and goes once //chrome hosts the extensions itself. The empty CEF `Panel`s that mark where the native panels show become a plain
   marker. `Rect` and `Size` become the engine's own.

### The order

Each commit keeps the app's behavior and passes `mise run check`:

1. Our own `Rect` and `Size`; the native panels' places without CEF `Panel`s.
2. `engine::post` and `post_delayed` take closures (the 37 tasks).
3. Startup, the message loop and the helper process behind the engine.
4. Profiles: request contexts, content settings, cookies, color scheme.
5. `Page` replaces `Browser` in the app's state and calls.
6. The tab pages' handlers, a group per commit: life span and popups; display and load; keyboard, focus, find
   and the context menu; requests, sign-in and downloads; permissions and media access.
7. The other pages' clients: developer tools, Picture in Picture, extension popups, password import.
8. DevTools messages and their observers.
9. The extensions' shim and bridge, Chromium's pages' and the permission windows.
10. URL requests, PDF printing, image downloads; then `shell` no longer imports `cef`.

Then a test copy, hidden on a scratch data directory, checks tabs, popups, Peek, downloads, find, the developer
tools and the extensions' popups before the pull request.

## 10. The //chrome engine's foundation (step 4)

Step 4 starts with what every ported feature needs, on 160.0.8195.7 (`engine/README.md`):

- **`engine/`**: the spike's C++ layer as production code, with no self-test, probe extension or demo
  session, and the same four patches. `build.sh` fetches the release tag in `chromium-version`, applies
  the engine and builds `chrome`; `sign.sh` signs the result as the releases are signed today.
- **The app as a library**: the `cef` feature, the default, builds the app that ships; `chrome` builds
  `app/src/lib.rs` as `libarbalete.dylib`, the native interface inside it. Chromium loads it from its
  framework's `Libraries`. `app/src/engine_chrome` is the engine module of section 9 on //chrome, the
  Rust side of `engine/arbalete/app.h`.
- **The C interface's first slice**: Chromium calls the app at startup, when a window opens (with the
  `NSView` over the column for its sidebar) or closes, and when a page opens, changes title or address,
  or closes. The app opens pages and posts tasks through a table of functions it gets at startup. A
  window is its browser's `SessionID`, a page its tab's handle.

Checked once, end to end, in a hidden copy on a scratch profile: Chromium loads the library, a SwiftUI
sidebar fills the column, the app opens the Today tabs of a generated session from Rust, and their titles
come back through Rust to the sidebar. The same copy, with the library in its framework and signed by
`sign.sh`, starts too. Applying the engine to the spike's build output and rebuilding took 34 s.

The prebuilt Chromium comes from `amenophis/cef-builds`: its `arbalete-engine` names the Arbalete commit to
build, and the release, `chromium-<version>-engine.<tree>`, is named by the hash of that commit's `engine/`
tree, so that the app finds the build of its own engine. A public build was ruled out: GitHub's Mac runners
have about 14 GB of disk for a 35 GB checkout, keep nothing between jobs, and stop at 6 hours.

Measured on that runner, official builds of 160.0.8195.7: the first, 2 h 14; the same engine again, 3 min
in all; a change to one file of `arbalete/`, 2 min 41 in all, of which the build is 1 min 23 (4 s to
compile the file, 63 s to link the framework). Fetching the PGO profiles, `gn gen` and packing the app take
the rest. A new Chromium tag is the costly case: a full build for a milestone, a point release not measured yet.

Each feature of section 2's table now ports on top of this: the interface grows by the calls that
feature needs, and `lib.rs` takes over the app's modules as they stop depending on CEF.

## 11. Tabs, Spaces and the sidebar (step 4)

The app's real sidebar (`SidebarView`) replaces the stand-in in the column, and core's model drives the
window's `TabStripModel`, with no new patch:

- **The model is the authority.** The displayed Space's selected tab is the active tab, its page opened when
  it has none; favorites and every Space's pinned tabs are Chrome's pinned tabs, then every Space's other
  tabs, in sidebar order. The app applies the model once the current task is done (`engine::post`), never
  while Chromium calls it: what it asks Chromium calls it back at once.
- **What the tab strip does on its own flows back**: titles, addresses, icons (kept where the sidebar
  loads them from, as the CEF build does) and loading. A tab a page or an extension opens stays outside the
  model until it commits an address past a blank one, then joins the displayed Space as a tab opened from
  the shown one; a tab an extension activates or closes is selected or closed in the model. When the active
  tab closes, the sidebar picks the next one, in the same Space, not Chrome's neighbor in the strip; and a
  window closing all its tabs reports none of them, so that they stay in the model. Chrome opens no pinned tab
  of its own at launch (`18-startup_tab_provider-cc.patch`): the app restores its own. Clearing Chrome's
  list as the window closed, as first done, was not enough: Chrome writes it again as the system ends the
  app, and the favorites and pinned tabs then came back as Today tabs.
- **A blank tab when the Space shows none.** Chrome keeps a tab active in a window and closes the window
  with its last tab: a Space with no selection shows a blank tab outside the model, closed once another
  shows.
- **The C interface** grows by `activate_page`, `close_page` and `arrange_pages` one way, and a page's
  opener, activation, loading and icon the other.
- **Unloaded tabs are discarded tabs** (decision 0004): every tab of the model is a tab of the window. One
  not loaded is added as session restore adds a background tab (`chrome::AddRestoredTab`, its address and
  title, nothing loaded) and discarded as Chrome discards one (`TabLifecycleUnitExternal::DiscardTab`), so
  extensions see it as `discarded`; showing it loads it in place. `restore_page` is the interface's call.
- **The session** is saved to the CEF build's store soon after each change and when the window closes, and
  restored at launch, in `ARBALETE_DATA_DIR` only until this engine ships.

Checked in a hidden copy on a scratch profile and data directory, with a generated session and a probe
extension: only the selected tab loads at startup; switching Spaces, selecting a Today tab, a pinned tab
and a favorite activate the right tab, with the tab strip in sidebar order and pinned as the model says;
a link opening a new tab, and an extension's `tabs.create`, `tabs.update` and `tabs.remove`, show in the
sidebar. At startup only the selected tab requests its page, the extension sees the others as discarded,
switching to a Space loads its tab in place, and a relaunch restores the saved session, a tab an
extension opened included. Not driven yet: windows after the first, closing from the sidebar's button (shown on hover only,
not reached in a hidden copy), dragging, the menus, back, forward and reload, and the Command Bar.

## 12. Everyday browsing (step 4)

What a day of browsing asks of the window, beyond driving its tabs from the sidebar, with no new patch:

- **Discards Chrome or an extension starts** reach the model: the sidebar shows the tab as not loaded.
  `WasDiscarded` reports both kinds, a discard in place and, on macOS, one that replaces the tab's
  contents, to the new contents' observer. `page_discarded` is the interface's call.
- **Back, forward and reload** from the sidebar's buttons act on the shown page, whose history and loading
  the sidebar shows; Chrome's own keys act on the active tab, which is the shown one. The interface grows by
  `go_page`, `page_can_go`, `reload_page` and `stop_page`. Chrome reports a title only as it changes, none
  going back to an entry, so each committed navigation reads the title again.
- **The Command Bar** is the CEF build's, above the page in a view beside Chrome's content view, whose hit
  test would keep its clicks. Chrome's keys for a new tab and for the address open it instead: taken as
  high-priority accelerators on the window's focus manager, before Chrome's, in the window the app drives
  only; the File menu's items stay Chrome's. It opens an address or a search in a new tab or in the shown
  one, and switches to an open tab, then gives the page the keyboard back. Section 35 adds the
  history's pages. The search engine's suggestions, the tab switcher and `arb://` addresses are not ported yet. The
  interface grows by `load_page`, `focus_page` and `window_command`.
- **The sidebar's menus** are the CEF build's native menus, shown at the pointer from a module both
  engines share (`app/src/popup_menu.rs`), each giving it what runs the item picked. On //chrome the
  commands an item runs wait until the menu is gone. What the menus of tabs, folders, favorites and Spaces
  do with the model alone is ported: duplicating, closing the tabs beside, new folders and renaming, a
  folder made a Space, a Space made a folder, the pinned address, removing a favorite or a Space, and
  dragging Spaces into another order. Closing a tab and dragging rows within or between Spaces were ported
  with the tabs. What needs a part of the window not ported yet, like splits, muting,
  profiles and GitHub folders, does nothing yet. The interface
  does not grow.
- **Every window** the app drives, not only the first: each has its own sidebar and its own view of the
  model, its displayed Space and each Space's selected tab, as in the CEF build. A new window, Chrome's or
  an extension's, shows the displayed Space without a tab, on the Command Bar. A tab is a tab of one
  window only: the window the user acts in, through its sidebar or its keys, takes the page it shows from
  another one, which then shows a blank page, like a Space without a selected tab. A window about to lose
  its last tab gets a blank page first, since Chrome would close it. The first window holds the tabs no
  window shows; a window closing leaves its tabs to it. An incognito window stays Chrome's, outside the
  model. The interface grows by `move_page`, Chrome's own move of tabs to another window. The session
  keeps one view, the focused window's: the other windows do not open again at launch yet.

## 13. Downloads (step 4)

Chrome's download core saves the files, where its settings say, and keeps a download going once its page
is gone: what `downloads-outlive-their-page.patch` gives the CEF build comes for free. The engine watches
each profile's `DownloadManager` from its first window, and each download started in this session, and
tells the app how it goes (`download_updated`): its address, its path once Chrome picks it, its progress
and its state, by an id of the engine's own, as each profile counts its downloads from 1, and the page it
came from, whose tab's profile it is filed under. Chrome's own history of past downloads stays out: the app keeps its list, as the CEF build
does (`app/src/downloads.rs`), and every window's sidebar shows it. Cancelling goes back to Chrome
(`cancel_download`); opening a file and showing it in Finder are the app's, shared by both engines
(`app/src/files.rs`). No new patch. Not ported yet: the profile's download location, which Chrome's
settings replace for now, and keeping the Web Store's packages out of the list.

## 14. Permissions (step 4)

Chrome's `PermissionRequestManager` keeps asking what a site may use, and keeps the user's decisions in the
profile's content settings, as the CEF build's prompt does through CEF's handlers. Only its prompt is
replaced: the engine sets each page's prompt factory to its own `PermissionPrompt`, which hands what is
asked to the app (`permission_asked`, by Chromium's names for permissions, like `camera_stream`) and takes
the answer back (`answer_permission`). The app shows the CEF build's prompt, at the top left of the page.
Chrome's bubble would hang from the location bar, which the window hides. Chrome destroys the prompt as its
tab hides and makes it again as the tab shows, so each window shows the prompt of the tab it shows. The
factory is set with `set_view_factory_for_testing`, Chrome's one hook for another prompt: no new patch, but
an upstream rename of the hook would need one, recorded here. Sharing the screen goes through Chrome's own
desktop media picker, a dialog over the page, with no code of ours. Not ported yet: asking before a page
opens another app (Chrome's external protocol dialog), the site controls, and the CEF build's own picker.

## 15. Split View (step 4)

> Changed by section 37: the engine lays out every page itself, the active one included, and the patch
> below is gone.

Arbalete's split holds up to four pages, side by side or one above the other, as Arc's does. Chrome's own
split holds two (`TabStripModel` checks for one or two tabs, and `MultiContentsView` has a start view and an
end view), so it is turned off (`kSplitViewDragAndDropEnabled`, which a link dropped on the page's edge
would use). Chrome still shows the active page, in its own view, and the engine shows the
split's other pages in web views of its own, over the same room (`show_panes`, the pages in order with their
parts of the room). One new patch, the fifth, `05-multi_contents_view-cc.patch`: `MultiContentsView` asks
`arbalete::ActivePane` where the active page goes while a split of ours shows, rather than filling the room
with it. It is the one place Chrome lays the active page out, with no hook to give it another place. Chrome
attaches a page to its own view as it activates it, so every page the engine shows leaves its view as the
active tab is about to change, and as a page it shows leaves the window or swaps its contents. The app then
shows the split again with the new active page. A click in another page of the split selects it once
the button is up (`page_clicked`, from the page's mouse-down, not its focus, which a page takes as it moves
between views).
The model's split commands are ported: split, separate, open in a split, switch, close and flip panes, and
even out two of them. Not ported yet: the handles that resize the panes, the panes' bars and the focused
pane's outline, dropping a tab onto the page to split it, adding a pane from the Command Bar, the toast
for a full split, and Chrome's sad tab for a crashed page beside the active one. A page beside the active
one is a background tab to Chrome: its permission prompts wait until it is selected.

## 16. Little Arbalete (step 4)

A Little Arbalete window is Chrome's popup window, the kind a page opens with `window.open`, with no
new patch: an extension's `windows.create` makes an app's popup, which stays Chrome's. Chrome makes it, with its tab and what a tab has:
the page's opener, which a sign-in popup sends its result to, its keys, and the extensions seeing it
as a window, its tab their active one while it has the focus. The engine lays the CEF build's bar over
its toolbar and title bar (`little_opened`, an `NSView` for it), and tells the app the page it shows
(`little_changed`). Chrome's toolbar stays under the bar, which takes its height, 35 points rather
than the CEF build's 46: Chrome lays the page out below it. Chrome's keys for the address edit the
page's address in the bar's Command Bar instead, and ⌘O moves the page into a Space. The page's
permission prompts are the app's, below the bar, as section 14's: Chrome's would show in the toolbar
under it. The app opens a window with `open_little`, Chrome's navigation to a new popup. Moving the
page into a Space is Chrome's move of a tab to another window (`move_page`): the page keeps its state,
and Chrome closes the window it leaves.

The links other apps ask to open go where URL Routing sends them, a Little Arbalete window or a tab.
The app takes the Apple event that Chrome's own handler would open in a tab of its last window, once
AppKit has installed its own handler at launch; while the app has no window, Chrome opens one for it. The Command Bar opening a window is the CEF build's,
and so is ⌥⌘N, which opens it from any app as the settings say.

Not ported yet: opening the page again in another profile, the extensions' menu, and ⌥⌘N while the app
has no window. A link that comes as Chrome launches, before
its first window, still opens in a tab, Chrome's way.

## 17. Peek (step 4)

Peek shows a link over the window in a card, as Arc's does. Its page is not a tab: the engine makes it, a `WebContents` of the window's profile outside
the tab strip, which the extensions and Chrome's session do not see, and hosts it in a web view of its own
over the room, as section 15's pages beside the active one (`open_peek`, `close_peek`, and `peek_page` for
its bar's back, forward, reload and stop). The engine places the card, 80% of the room's width, centered,
12 points from the window's top and bottom, and tells the app where (`peek_placed`) and what its page shows
(`peek_changed`). The app draws the CEF build's card, its bar and controls over it, with a hole where the
page shows, and the room behind it faded. Its controls close it, or open its address in a tab or a split, and
Chrome's keys for closing a tab and opening a file do the first two while it shows. What the page opens
elsewhere, its popups among them, opens as a tab's would, from the window. Peek goes as another page shows,
and it destroys its page later than it goes, as a key that shows another tab runs within the page's call.

A page opens Peek two ways, as in the CEF build, and each takes a patch, as Chrome has no hook for either:

- `06-browser_web_contents_delegate-cc.patch`: a link clicked with ⇧, which Chrome opens in a new window.
  `BrowserWebContentsDelegate::OpenURLFromTab` is where every tab's link to a new window goes, and its
  popup blocker and navigation follow at once, so `arbalete::OpenInPeek` is asked first. It takes only the
  page's own links: the context menu's "Open Link in New Window", which the browser starts, stays Chrome's.
- `07-chrome_content_browser_client-cc.patch`: a link the user follows from a pinned tab or a favorite to
  another origin, as in the CEF build, which the tab does not follow; not a move back or forward in its
  history. Only a navigation throttle can cancel a navigation before it starts, and Chrome makes the throttles of every navigation in
  `ChromeContentBrowserClient::CreateThrottlesForNavigation`, which adds `arbalete::AddThrottles`'s.

The engine asks the app (`peek_link`), which knows the pinned tabs and favorites, and shows the link in Peek.

Not ported yet: the card growing from the link, its bar's color from the page, an Easel or a Boost in Peek,
and what Chrome's tab helpers give a tab, its permission prompts and JavaScript dialogs among them: Peek's
page has none, so a site's request there is denied and its alerts do not show. Keeping its page opens its
address again, without its history or state. A link clicked with ⇧ from an extension's popup still opens a window.

## 18. Boosts (step 4)

Boosts reach the pages as in the CEF build (decision 0010), through a DevTools session of the app's in
each page, with no new patch. The engine attaches the app as a client of the page's
`content::DevToolsAgentHost`, Chrome's own for its DevTools, the first time the app sends the page a
message (`send_devtools`), and hands it the answers and events (`page_devtools`), once the current task
is done, as the app may be sending as they come. The session lives as long as the page's contents: a tab
whose contents Chrome replaces, as it discards one, gets a new one, and the app gives its scripts again,
as it does when Chromium lets a session go sooner, which the engine tells it (`Inspector.detached`).
Every page of the app's windows gets its profile's active Boosts, read from and saved to
`boosts.json` in the profile's folder, in `ARBALETE_DATA_DIR` only until this engine ships:
`Page.addScriptToEvaluateOnNewDocument` before the page's own scripts, the CSS applied again at once to
the open pages of a Boost's site as it changes, and a loaded page reloaded when its JavaScript changes:
a tab not loaded gets the scripts as it loads. The
CEF build's editor is the panel over the shown page, with its zap picker in a world of its own; New
Boost in the Command Bar opens it. The app's side of the session (`app/src/chrome/devtools.rs`) numbers
the messages and hands each answer to whoever asked; Easels, media and the developer tools will speak
through it too.

Not ported yet: the code's editor, Monaco, which the Chromium app does not bundle; the site controls,
which list the Boosts and turn them on and off, and so a Boost of the menus; Boosts in
Peek's page and in Little Arbalete windows; importing Arc's Boosts; and the editor's place in a split,
which is the whole room rather than the active pane.

## 19. Easels and captures (step 4)

Easels and page captures come as in the CEF build (decision 0009), with no new patch and no new call
in the engine's interface: they are the app's, over the page's DevTools session of section 18. An Easel
tab keeps its `arb://easel/N` address in the sidebar's model, while Chrome's tab, which needs one of its
own, shows `about:blank`; the CEF build's board, the native view, covers the room while that tab is
shown alone, and its title and address stay the Easel's. Boards are saved in the `Easels` folder of the
data folder, as in the CEF build. The capture commands ask the shown page for its picture
(`Page.captureScreenshot`, the whole page from `Page.getLayoutMetrics`) and, to pick a part of it, for
its blocks, then show the CEF build's veil and bar over the room; a capture goes to an Easel already
open, whose board adds it itself when the interface holds it, or to a new one, opened behind the
page.

Not ported yet: live captures, which follow the page; the Easel in Peek; an Easel in a split, and capturing a page in one; showing a new Easel made from a
capture, which the CEF build shows in Peek; and sweeping the boards of Easels no longer in any
sidebar.

## 20. Sound and media players (step 4)

The tabs' speakers and the sidebar's media players come as in the CEF build (decision 0014), through
the page's DevTools session of section 18, with the CEF build's scripts, now files both builds
include: each frame's watch of its media in a world of its own, frames of other sites through their
own sessions, and the page's Media Session actions kept for the players' buttons. A page is hidden
while no window shows it, alone or in a split, which the tab model knows as it lays the windows out.
Muting is the engine's one new call (`mute_page`), Chrome's `SetTabAudioMuted` with the tab speaker's
reason, which Chrome's sound setting leaves alone as the tab navigates; the app gives it again to the
new contents of a tab Chrome discards. No new patch.

Not ported yet: a call's player, its microphone, camera and leave buttons, which wait for the engine
to tell which pages use the camera or the microphone; and waking a page Chrome froze, which the CEF
build does as its player plays it.

## 21. Picture in Picture (step 4)

Picture in Picture is Chrome's own: the floating video window and the Document Picture-in-Picture
window open as in Chrome, outside the windows the app drives, which are Chrome's normal ones, and
their back to tab button activates the tab, which the sidebar follows. As in the CEF build
(decision 0014), a tab left while its video plays with sound goes on in the floating window, with
the CEF build's script, now a file both builds include, run through the page's DevTools session as
the page is hidden; the window closes as the tab shows again. The settings turn it off, for all sites
or some. No new patch and no new call: the CEF build's own windows for Document Picture-in-Picture,
its watch of the back to tab button and its closing of the window with its page are Chrome's here.

Not ported yet: a call's window, Google Meet's, as its tab is left, which waits for the engine to
tell which pages hold a call, and which Chrome's own automatic Picture in Picture may open already
for a site that offers it, after asking the user: not tested, as it needs a call; floating the videos of a window that goes out of sight; and the site
controls' switch, which the settings file holds until they are ported.

## 22. The import assistant (step 4)

> Changed by section 38: each browser profile goes into its own profile.

The import assistant comes as in the CEF build (decision 0007), over the window's room: the same
view, the browsers found in the user's home (`ARBALETE_HOME` in tests), read on a thread of its own
by the core, whose Spaces, tabs, favorites, folders, splits and icons go into the sidebar's model,
Arc's Easels into the data folder and Arc's Boosts into each profile's, as the CEF build does. The
history goes into Chrome's, through the engine's one new call, `import_history`, Chrome's
`HistoryService::AddPagesWithDetails` as its own importers use it, in the window's profile: this
engine runs every profile of the sidebar in one Chrome profile so far. A large history is listed on
a thread of the app's and parsed on one of Chrome's, as the CEF build merges it on a thread of its
own. The engine's `post` now
takes work from any thread onto the main one, which the import's thread needs. No new patch.

The welcome flow, which imports at the first launch, comes in section 25.

## 23. The extensions an import finds (step 4)

> Changed by section 38: they are offered and installed for the profile each browser profile was
> imported into.

As in the CEF build (decision 0008), the assistant goes on, once an import is done, with the Chrome
Web Store extensions of the Chromium profiles imported, Arc's included, each with a switch, all on.
Those already in Chrome's profile are left out. That profile holds every profile of the sidebar on
this engine, so an extension found twice is offered once. "Add" installs those left on, as decision
0008 does with its patched CEF: Chrome's own `WebstoreInstallWithPrompt`, with no prompt and no
bubble, which still checks the store's signature, its blocklist and the manifest the store gives.
Here that is a subclass in the engine, not a patch. The engine has two new calls:
`has_extension`, which says whether a profile has an extension, and `install_extension`.

The reading of a profile's extensions, from its `Secure Preferences` and their manifests, moves
from the CEF build's code into the core, which both builds share.

The package Chrome downloads for each is not the user's download: the downloads list leaves it out,
as it does Chrome's own.

## 24. The cookies and saved passwords an import brings (step 4)

> Changed by section 38: they go to the profile each browser profile was imported into.

As in the CEF build (decisions 0012 and 0015), the assistant offers the cookies and the saved
passwords of the Chromium browsers ticked. Each browser's key is read once, in the user's
keychain, on the import's thread, where macOS asks the user. The core reads and decrypts the
cookies and passwords, then drops the key. The reading and its error lines move into the core
(`import::secrets`), and the keychain read into `app/src/keychain.rs`, which both builds share.

They go into Chrome's own stores, in the window's profile, which holds every profile of the
sidebar on this engine, through two new engine calls:

- `import_cookies`: `CanonicalCookie::FromStorage`, then the profile's cookie manager.
- `import_passwords`: the profile's password store.

Each takes every browser's at once, and leaves out what the profile already has, the newer
sign-in: a cookie with the same name, domain and path, or a password for the same site and user
name. When two browsers have one, the first browser's goes in. Chrome's own `AddLogin` keeps
neither rule: it adds a second password for the same site and user name from another page, and
replaces one saved from the same form. When the store cannot be read, no password is added. The values exist only in memory, and in the JSON handed to the engine, which logs
nothing of it. A toast tells how many were imported, or which browser's were not and why.

Chrome keeps its own key in the keychain item its branding names. A patch,
`08-keychain_password_mac-mm.patch`, gives Arbalete's: "Arbalete Safe Storage", the item the CEF
build already keeps its key in. A second patch, `09-keychain_key_provider-mm.patch`, keeps the
CEF build's rule (`mock_keychain` in `mac.rs`): a run on a data folder of its own
(`ARBALETE_DATA_DIR`), as tests and development runs are, keeps Chrome's key in memory, as
`--use-mock-keychain` does, and never reads or makes the user's real one, which a stray new item
would replace. A test's fake browsers give their key in `ARBALETE_TEST_SAFE_STORAGE`, read only
when `ARBALETE_HOME` points the import at a fake home: tests never read the keychain.

## 25. The welcome flow (step 4)

The welcome flow of decision 0007 comes as it is: the CEF build's window (`Onboarding.swift`).
It is run by the model of the //chrome window it shows in front of, which waits behind it, out of
sight, until the flow ends.

- **When.** It shows at the very first launch, as the first window is ready: with no settings
  saying it ended, and the sidebar untouched as the session loaded. Not without a data folder, as
  in a scratch copy, where nothing would remember it ended. "Show Welcome" shows it again by hand,
  or brings it to the front. The window it shows over closing closes it too, and it shows again at
  the next launch.
- **Ending.** Its end or "Skip setup" saves the `onboarded` setting, which this engine now writes.
- **Importing.** Its import step runs the import assistant's import (sections 22 to 24). An
  import the flow started tells the flow what came, rather than offering the extensions in the
  assistant or telling the cookies and passwords in a toast. The extensions it picks are installed
  at once, silently, rather than once the flow ends: no prompt or window comes in its way, and its
  text no longer asks to confirm each, on this engine only.
- **The shortcuts step** shows only with Arbalete's menu, whose keys it teaches and reads. This
  engine has Chrome's menu, where those keys are not Arbalete's yet, so the flow ends at the
  default browser step.
- **No engine change.**

## 26. AppleScript (step 4)

Decision 0017's dictionary and objects come as they are (`Arbalete.sdef`, `Scripting.swift`).
They read the //chrome windows' interfaces as they read the CEF build's: each window's model, its
state and its host window. They act through the same commands.

- **The dictionary.** Chromium's bundle names `scripting.sdef` as its dictionary. A patch,
  `10-chrome_BUILD-gn.patch`, makes that file Arbalete's: `build.sh` copies
  `app/resources/mac/Arbalete.sdef` into `//arbalete`. Chrome's own scripting classes stay built,
  but no term names them, and Chrome's "Allow JavaScript from Apple Events" setting no longer
  applies. As in the CEF build, `execute` runs without a setting to allow it.
- **`execute`** runs its script through the app's DevTools session in the tab's page (section 18),
  with the CEF build's `Runtime.evaluate` and its reading of the result, which both builds share
  (`javascript.rs`). A tab without a loaded page, discarded or never shown, fails, and so does a
  script whose page closes, is discarded or loses its session before it ends, rather than
  waiting for an answer that will not come.
- **`make new window`** opens one as Chrome's New Window does: a new engine call, `open_window`.
- **The library** keeps `Scripting.swift`'s classes, which only the dictionary names, through one
  symbol it must link (`build.rs`); the CEF build's app keeps every class.

A script sending Apple events to the app needs the user's Automation consent, once per app, as for
any app.

## 27. DevTools (step 4)

> Changed by section 37: each pane of a split docks its own page's DevTools.

Chrome's own `DevToolsWindow` docks into the page's place, which the engine lays out (section
15). Chrome's menu, its keys and the page's "Inspect" open it.

- **In a split**, the docked DevTools show in the active pane, as Chrome lays out only that
  pane's container. Another pane shows its page alone, and its DevTools come back when it is
  active again.
- **Undocked**, the DevTools are Chrome's own window.
- **The Command Bar's "Developer Tools" and the Boost editor's button** show them or close them,
  as Chrome's menu does, through a new engine call, `toggle_devtools`.
  They act on the window's active tab: while Peek shows, the page under it, as Peek's page is no
  tab (section 17).
- **Not ported:** the developer bar, which opens one panel or inspects an element
  (`Command::DevToolsPanel`), and the CEF build's page menu, which inspects a point
  (`Command::DevTools` with one). Neither shows on this engine yet; Chrome's page menu inspects.

## 28. Chromium pages and print preview (step 4)

Decision 0019's pages need no patch on //chrome. Chrome's WebUI pages, `chrome://extensions`,
`chrome://history`, `chrome://settings` and `chrome://downloads` among them, open in tabs of the
sidebar as any page. Chrome's print preview, `chrome://print`, shows over the window from Chrome's
menu. The CEF build's `alloy-webui.patch` and its printing through a PDF have no counterpart.

- **The Command Bar's "Manage Extensions", "Add Extensions" and "View Page Source"** open the
  same pages as in the CEF build, in a tab: `chrome://extensions`, the Chrome Web Store, and the
  shown page's source, but not a new tab's, an Easel's or a source's. Before, they did nothing on
  this engine. A page's source keeps its `view-source:` address in the sidebar, as Chrome's
  address bar shows it, so it reopens as a source. The store first shows Google's consent page, as for any first visit to a Google
  site. Its installs go through Chrome's own flow, with none of the CEF build's work around the
  windows Chromium opened by itself.
- **Not decided:** `chrome://settings` still shows "You and Google". The table above lists the
  options, which wait for a product decision. Arbalete's toolbar, which the
  Command Bar opens in the CEF build, is not ported yet.

## 29. The user agent (step 4)

The CEF build sends Chrome's user agent, which sites such as WhatsApp Web check, with
"Arbalete" among the client hints' brands (`user-agent-brand.patch`). Chromium's user agent is
already Chrome's. A one-line patch, `11-user_agent_utils-cc.patch`, makes "Arbalete" the
browser's brand in Chromium's brand list, which a Chromium-branded build leaves empty, as Brave
does. Every path takes it from there: the `Sec-CH-UA` headers of navigations and of a page's
requests, and `navigator.userAgentData`. The list shuffles it with Chromium's brand and the GREASE
one. Its version is Chromium's, as for Chromium's own brand, rather than the app's.

The product's name, identifier, icon and data folder are section 30's.

## 30. Branding (step 4)

Decided on 2026-12-09: this engine's app takes the CEF build's identity now, so that the switch
(step 5) changes nothing macOS ties to it: permissions, the default browser and the keychain item.

- **Name, identifier and icon**: those of `mise run app`, a development bundle, "Arbalete Dev"
  (`io.github.amenophis.arbalete.dev`) with its dashed icon, unless `ARBALETE_BUNDLE_ID`,
  `ARBALETE_BUNDLE_NAME` and `ARBALETE_ICON` name a release's, as `mise run release` does.
  `engine/build.sh` writes them into Chromium's `BRANDING` file and its `app.icns`, which it
  restores before each build. The app, its framework and its helpers take the name.
- **The name in Chrome's menus** ("About", "Hide", "Quit"): `13-chromium_strings-grd.patch`
  makes the product name, which is not translated, "Arbalete", a development bundle's too, whose
  Dock and Finder name stays "Arbalete Dev". Chrome's other sentences that name "Chromium" are
  translated with the name in them: they stay. Those are its settings and dialogs, the window
  title's suffix (" – Chromium") that the Window menu and Mission Control show, and the reasons
  macOS gives as it asks for the camera, the microphone, the location or Bluetooth
  (`InfoPlist.strings`).
- **The icon**: `12-app-Info-plist.patch` drops `CFBundleIconName`, so that macOS shows the
  bundle's `app.icns` rather than Chromium's compiled asset catalog.
- **The data folder**: the same patch sets `CrProductDirName`, so that the Chromium profile is in
  a `Chromium` folder of the app's data folder (`Arbalete Dev/Chromium`). The CEF build's profile
  is the data folder itself: neither engine reads the other's. Bringing the CEF profile over is
  the switch's migration.
- **The keychain**: the item is already the CEF build's (patch 08). Like the CEF build's, a
  development bundle never reads or makes the real one: `09-keychain_key_provider-mm.patch` now
  takes the mock keychain for an identifier with a `dev` part, as for `ARBALETE_DATA_DIR`.
- **Crash reports**: Chromium keeps them in its default data folder whatever `--user-data-dir`
  says, so in the app's real one now. `14-chrome_paths-cc.patch` keeps a run on
  `ARBALETE_DATA_DIR`'s in that folder, so tests never write the real one.
- **Chromium's first run**: Arbalete has its own welcome and asks to be the default browser
  itself. `15-chrome_main_delegate-cc.patch` gives the browser process `--no-first-run` and
  `--no-default-browser-check`, so Chromium's welcome page and its default browser bar never
  show. `16-infobar_utils-cc.patch` drops the bar saying that Google API keys are missing:
  Arbalete ships without them on purpose.
  The first flag also turns off Chromium's help bubbles and its offer to install the app when it
  runs from its disk image.
- **After a crash**: Chromium offers to restore the session in a bubble anchored to its menu
  button. Arbalete hides that button, so showing the bubble crashed Chromium, again at every launch.
  The same patch gives the browser process `--hide-crash-restore-bubble`, as Arbalete restores its own
  tabs. Chromium then takes the launch for a normal one: the session cookies not used since go after a
  minute. The app's window tells Chromium the crash is known, as closing the bubble did, else every
  later launch would count as one after a crash.

A development bundle of this engine and one of the CEF build share an identifier, so only one of
them should be installed or registered as the default browser at a time; they share their
preferences (`NSUserDefaults`) too. macOS asks this engine's app again for what it allowed
Chromium, such as reading the Documents folder.

## 31. Undoing and reopening (step 4)

Decided on 2026-12-10. The sidebar's edits undo and redo, and the tabs closed reopen, as in the CEF
build, from the app's model rather than Chrome's:

- **Closed tabs** are the app's own list, which both engines now share (`app/src/closed.rs`): the last
  25, until the app quits, each going back in its folder, section or split. Chrome's own list
  (`TabRestoreService`) knows nothing of Spaces, folders or splits. A tab a page, an extension or
  Chrome's menu closes joins it too. Tabs closed go to the archive, which the library shows (section 34).
- **Undo and redo** take the sidebar back and forth (`arbalete_core::undo`). Each command of the user
  that changes it is one edit, those it runs on the way included.
- **The keys**: ⌘W and ⇧⌘T go to the app's sidebar, taken as ⌘T is (section 12): a tab closed with
  ⌘W is an edit like another. Chrome's Undo and Redo menu items become the CEF build's
  (`ChromeSidebar.swift`): a page gets ⌘Z first, a text field, an Easel or the Boost editor's code
  undoes its own, and the sidebar the rest.
- **Out of the user's commands**, as a page or an extension closes its tab, the edits before can no
  longer be undone, as in the CEF build: ⌘Z then reopens what closed last.
- **Clear Today** and **Copy URL** in the Command Bar work as in the CEF build, with their toasts.

No new patch nor call in the C interface. Not ported yet: the history of a tab reopened, whose page
loads afresh (the CEF build keeps the page for a while), and putting back a deleted Space once the
sidebar changed out of the user's commands.

## 32. Hiding the sidebar (step 4)

> Changed by section 37: the window and the sidebar's place in it are ours, and the patch below is gone.

Decided on 2026-12-10. The sidebar hides and shows as in the CEF build: ⌘S, its button or the
Command Bar hides it, the window's left edge then reveals it above the page, and beside an empty
Space it floats instead of hiding. Both engines share these rules (`app/src/sidebar_mode.rs`).

- **The column goes, rather than collapses.** Chrome's own collapsed vertical tabs keep a rail of
  icons, and expand on hover over it: not Arc's. Chromium can already lay a window out without the
  column, as it does for a page in full screen: `17-browser_view_layout_delegate_impl-cc.patch` has
  it do so while the app hides the sidebar (`IsSidebarHidden`).
- **The floating sidebar is the CEF build's** (`SidebarHost` in `Window.swift`), above the page. One
  view moves between it and the column, so the sidebar keeps its state.
- **Two calls** in the C interface: `show_sidebar`, and `in_page_full_screen`, as the window's edge
  reveals nothing over a video in full screen.
- **⌘S** is a menu item's, Toggle Sidebar, rather than taken in the window as ⌘W is: the page gets it
  first, so a document editor saves. Chrome's item that saves a page stays, without its key, which
  still saves in a window without a sidebar.

Not ported yet: the slides of the sidebar and the page, which move at once; resizing the sidebar; the
toast that tells of a tab opened behind while the sidebar is hidden; a second ⌘S taking the key back
from a page that keeps it, which comes with the shortcuts' settings.

## 33. The settings (step 4)

> Changed by section 38: the profiles can be created, deleted and given a download location, and the
> sites kept awake go to every profile.

Decided on 2026-12-10. Arbalete › Settings… (⌘,) and the Command Bar open the CEF build's settings
window, rather than Chrome's page, which All Settings, under a profile, still opens. Both engines share
what it shows and changes (`app/src/settings.rs`). It offers only what this engine applies.

- **Chrome applies its own settings** where it has the same ones. Warning before quitting is
  Chrome's, which asks to hold ⌘Q, instead of the CEF build's question; its menu item goes, so that
  the settings window alone changes it. Saving memory is its Memory Saver. The app sets both as each
  window opens and at each change, so a change made in Chrome's own page lasts until then only.
- **Memory Saver saves less than the CEF build.** It unloads a tab hidden for 4 hours; the CEF build
  pauses it after 5 minutes and unloads it after an hour. It never unloads a pinned tab, which
  Arbalete's favorites and pinned tabs are to Chrome, nor the tabs its own rules protect, like those of
  sites allowed to notify.
- **The sites kept awake** join Chrome's list of sites to keep active, which also keeps those added in
  Chrome's page.
- **Two calls** in the C interface, `apply_settings` and `keep_awake`. No new patch.
- **Archiving** works as in the CEF build: a "Today" tab left unshown longer than its profile allows
  is archived, checked every minute. The tabs any window shows count as shown.
- **Restoring the session**, turned off, starts every Space without its "Today" tabs, on the Command
  Bar.
- **The Command Bar** now gets the sites its site search knows, which the settings change.
- **⌥⌘N** follows its setting at once, and the settings tell when another app has it.

Not ported yet, and left out of the window: the Shortcuts pane, with how ⌘1 to ⌘9 count, which comes
with the app's menu; creating and deleting profiles, and a profile's download location, which come with
profiles of their own in Chrome, as one Chrome profile holds them all for now; and the search engine's
suggestions, which the Command Bar does not show yet. The site controls, which keep a site awake, are
not ported either: the settings only let such a site sleep again.

## 34. The library (step 4)

Decided on 2026-12-10. The library is the CEF build's view (`app/macos/Library.swift`), with its media,
downloads, Spaces, Boosts and archived tabs, opened from the sidebar's button and the Command Bar.

- **Over the page, not beside it.** The library needs 180 points more than the sidebar, and its Spaces
  nearly the whole window. Chrome keeps its column under 400 points, so the sidebar moves to a wider
  panel over the page's edge, which the page does not see. The CEF build moves its page aside.
  The panel goes while a page fills the window in full screen. Peek, whose page shows under it, closes
  the library, and the library closes Peek.
- **With the sidebar hidden**, the one floating over the page takes the library's width too. The CEF
  build's keeps the sidebar's, which cuts the library.
- **Archived tabs** come from the app's model. The list is sent again as tabs join or leave it, as the
  library names the tab to restore by its rank.
- **Boosts** are those of the profile of the Space shown, which its rows act on: the Boost editor's may
  be another's. One opened from the library shows its site in
  a tab, where the CEF build uses Peek.
- **Pictures and videos** open in the CEF build's viewer, over the window, and Save to Library keeps a
  capture there. Both engines share how a capture is kept (`app/src/downloads.rs`).
- **No new patch nor call** in the C interface.

Not ported yet: the swipes that open and close the library; its slide; and a Space's profile.

## 35. History (step 4)

> Changed by section 38: each profile has its own history.

Decided on 2026-12-10. Chrome keeps the history, and the app keeps none of its own on this engine.

- **The Command Bar** lists the pages visited that answer what is typed, and with nothing typed the
  sites visited most, as in the CEF build. A Little Arbalete window's bars list them too. The engine finds
  the pages whose address or title holds the text, the 200 most visited (`find_history`), and the app ranks
  them as the CEF build does (`arbalete_core::history::rank`).
- **Not Chrome's own search** (`HistoryService::QueryHistory`): it finds the start of words only, so
  "hub" misses GitHub, and reads the visits of each page found. This reads the table of addresses once,
  on the history's own thread: about 40 ms for 60,000 pages. The open tabs wait for that answer, so
  as not to jump as the pages join them: a large import under way, which that thread runs, delays both.
- **The menu of the Back and Forward buttons** lists the page's own history (`page_history`).
- **The icons** are those Chrome found, read from its database as in the CEF build, so both answers give
  the profile's directory.
- **Show History** opens Chrome's page, `chrome://history`, as in the CEF build.
- **One Chrome profile** holds the history of every profile of the sidebar, until profiles are ported.

The interface grows by `find_history` and `page_history`. No new patch.

## 36. Creating Spaces and their themes (step 4)

> Changed by section 38: a Space's profile can be picked.

Decided on 2026-12-10. A new Space, its name, its icon and its theme are the CEF build's: the form in
the sidebar, the icon picker and the theme picker (`app/macos/SpaceDraft.swift`, `EmojiPicker.swift`,
`ThemePicker.swift`). Both engines share how a Space is made and where its picker shows
(`app/src/spaces.rs`).

- **The sidebar shows the Space's colors**, over the desktop blurred through the window, and so does the
  library. The CEF build tints its whole window. Here Chrome paints the rest, around the page, in its own
  colors: the theme's do not reach it yet.
- **Light or dark**, when the focused window's Space forces it, applies to the panels, the pages and
  Chrome's own interface, as in the CEF build: Chrome follows the app's appearance.
- **A site's icon** for a Space comes from Chrome's database of icons, as the history's do. An image
  picked is kept in the profile's folder. Icons that nothing shows any more, the archived tabs included,
  are deleted at launch.
- **A theme's changes** undo as one, as the dots are dragged.
- **A window closing** on the form of a new Space drops the Space, as Cancel does.
- **No new patch nor call** in the C interface.

Not ported yet: the swipe past the last Space, which creates one; and a Space's profile, as one Chrome
profile holds them all for now: the form, the menu and the library name it, but picking another does
nothing.

## 37. Arbalete's own window (step 4)

> Changed by section 38: the window holds one browser per profile.

Decided on 2026-12-10. Replaces option C of section 2 by its fallback, B, for the main window.

A Space has a profile, and a window shows Spaces of several profiles. A Chromium `Browser`, its tabs and its
`BrowserView` belong to one profile for life, so Chrome's window cannot show two. Arc answers with one window
of its own, and behind it a browser per profile, made as a Space needs it. We do the same: the window is
Arbalete's, hosts the pages itself, and no Chrome window exists. This section covers the window, with one
profile. Several profiles come next.

**Why not one Chrome window per profile, swapped as the Space changes?** Two windows to keep at the same
place, size, desktop and full screen, and a swap the user sees.

**The window** (`engine/arbalete/browser/arbalete_frame.mm`) is a Views window, so Chrome's own bubbles and
dialogs attach to it. It has the sidebar's view, the pages' room, and nothing else of Chrome's window. Chromium
already lets a browser live without a `BrowserView`, for its WebUI browser, so most of Chrome copes:

- **The pages** are in Chrome's own page view (`ContentsWebView`), with its status bubble and its page for a
  crash. One pane shows the active page, and a split has one per page. Each pane docks its page's DevTools.
- **Full screen** reuses the WebUI browser's, with Chrome's bubble that tells how to leave it.
- **The find bar** is Chrome's, at the top right of the active page. **Infobars** are above the pages.
- **Chrome's bubbles that hang from its toolbar**, like a password's, hang from the room's top right corner.
- **Keys**: the menu's go through the menu, as in Chrome's window. An extension's keys still run its
  commands, and the key of its action opens its popup beside the sidebar, which Chrome's toolbar did.

**Little Arbalete windows, incognito windows and pop-ups stay Chrome's.** They have one profile.

**Patches**: three go, seven come, so the engine carries 22 instead of 18.

| Patch | Why |
|---|---|
| `04-browser_window_factory-cc.patch` | Chrome makes our window instead of its own |
| `05-browser_window_features-cc.patch` | The browser's features take their focus manager, full screen and find bar from it |
| `17-sad_tab_controller-cc.patch` | A crashed page looks for the `BrowserView` and stops the browser without one |
| `19-devtools_ui_controller-cc.patch` | DevTools that dock ask us for their place |
| `20-toast_controller-cc.patch` | Chrome's toasts, like that of a link copied, look for its window's views and stop the browser without them |
| `21-storage_pressure_bubble_view-cc.patch` | The warning of a full disk crashes without a `BrowserView`: it does not show |
| `22-browser_commands-cc.patch` | Closing a tab that an extension pinned does the same: it now asks the window for its key |
| Gone: `browser_view`, `multi_contents_view`, `browser_view_layout_delegate_impl` | They bent Chrome's window to ours |

**What it costs.** Chrome code that asks for the `BrowserView` gets none. Most of it checks, and does nothing.
Some does not and crashes the browser, like the four places patched above. The others found are out of reach:
they need Google's own build, its updater or a company's policy. An upstream change can add one, so each
Chromium update must look for new calls to `GetBrowserViewForBrowser` and run the features above, a crashed page
and a link copied included.

Not done: Chrome's side panel, its tab search, its sharing, its zoom and bookmark bubbles and its feature tips
have no place to show. The page is flush with the sidebar, without Arc's margins in the Space's color.

No new call in the C interface.

## 38. Profiles (step 4)

Decided on 2026-12-10, with section 37. Each profile of the sidebar is a Chrome profile of its own, as in
Arc: its cookies, history, passwords and extensions apart.

- **Its folder** in Chrome's data folder: the first profile, the Default one, which cannot be deleted, has
  Chrome's first one (`Default`); the others are named after their id (`Profile 20`), as the CEF build
  names their folders in its own.
- **A window holds one browser per profile** whose pages it has, made as the first page of that profile
  opens in it, and gone with its last tab. Each browser has its own room, with its panes and infobars. The
  window shows the room of the page it activated last, so a Space's page shows in its profile. For the app,
  the window keeps the id of its first browser, opens with it and closes with the last one. The menu, the
  keys, the extensions' actions and Peek are those of the profile shown, whose browser Chrome sees as the
  active one. The extensions' own keys, apart from their actions', are those of the profile of the
  window's first browser: the window takes one registry of them for each key.
- **A page stays in its profile**: a tab moved into a Space of another profile, or whose Space changes
  profile, closes and opens again in the new one, unloaded until it shows.
- **Close Window and the window's close button** close every browser of the window. A page asking the
  user to stay keeps only its own browser, and the window with it. A browser leaves the window alone as
  its last tab closes or as its profile is deleted.
- **Chrome's profile picker** no longer shows at launch, which it does once there are several profiles: a
  launch opens a window of the profile used last, which the app fills with its Spaces.
- **Creating and deleting a profile, a Space's profile and the download location** come from the CEF
  build's settings, menus and dialog. A profile deleted goes through Chrome's own deletion, which closes its
  tabs and deletes its folder.
- **Imports** put each browser profile's cookies, passwords, history and extensions into the profile it was
  imported into.
- **The download location and the sites kept awake** go to each profile as its first page opens: Chrome
  keeps them per profile, and loads a profile only once a page needs it.

The interface: `open_page` and `restore_page` take the profile; `keep_awake`, `import_history`,
`import_cookies`, `import_passwords`, `has_extension` and `install_extension` take a profile instead of a
window; `set_download_folder` and `delete_profile` come. No new patch.

Not done: a page that an extension opens in a profile not shown joins the Space shown, then opens again in
that Space's profile; the Chrome pages that the profile settings open (history, passwords, extensions) show in the
profile shown; Chrome's own pages call a new profile "Person 2"; extensions see one window per profile.

