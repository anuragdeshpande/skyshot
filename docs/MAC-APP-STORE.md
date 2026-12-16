# Skyshot in the Mac App Store: plan

Status: agreed with the owner on 13 Dec 2026, after 2.5.0 shipped. Step 1 is done: the
sandboxed trial (`--features appstore`, mac/bundle-appstore.sh, "Skyshot Store Trial.app") ran on
the owner's Mac on 13 Dec 2026 (f09732d); its results are below. Nothing was sent to Apple, and
nothing goes there without the owner's word in chat.

## Why, and what stays as it is

The owner sees real potential in the Mac App Store ("Mac users are ready to pay for a polished
app"). The GitHub download stays free under GPL-3.0 with its own updater. The App Store build is
a second way to get the same program: a store page, updates through the App Store, no
"unidentified developer" step.

Licences allow it. Every dependency is MIT, Apache-2.0, BSD or Zlib (checked 13 Dec 2026, 82
crates for aarch64-apple-darwin, no GPL), and the owner is the only author of Skyshot's own
code, so he may also publish it under Apple's terms. Check again before each submission with
`cargo metadata --filter-platform aarch64-apple-darwin` if a dependency was added, and before
taking outside contributions into the Mac build.

Bundle ID: `com.zoranmod.skyshot`, as today.

## Who does what

**The owner** (only he can):
- Join the Apple Developer Program (99 USD a year, as an individual, with his Apple ID).
- In App Store Connect, accept the agreements. For a paid app, also the tax form and bank
  account (the same work the Microsoft Store still needs for its 2.99 USD).
- Reserve the name. "Skyshot" may be taken; the Microsoft Store uses "Skyshot - Screenshot &
  Recorder".
- Decide the price. Microsoft Store: free for a limited time, then 2.99 USD.
- Try every TestFlight build, and click Submit for Review.

**The Mac session** (the build):
1. A sandboxed build variant (a cargo feature such as `appstore`, or a build flag) of the same
   code, with these entitlements and nothing more:
   - `com.apple.security.app-sandbox`
   - `com.apple.security.files.user-selected.read-write` and
     `com.apple.security.files.bookmarks.app-scope`: the screenshots and recordings folders the
     user picks are kept as security-scoped bookmarks.
   - `com.apple.security.assets.pictures.read-write`: the default folder in Pictures.
   - `com.apple.security.network.client` and `com.apple.security.network.server`: Devices
     (LAN). Also `NSLocalNetworkUsageDescription` and `NSBonjourServices` in Info.plist.
   - `com.apple.security.print`: without it the sandbox sees no printers (found in the trial).
   - Screen recording works in the sandbox through the system permission (ScreenCaptureKit);
     the permission texts in Info.plist say plainly why.
   - Devices uses UDP broadcast and TCP, not Bonjour, so `NSBonjourServices` is not needed.
     The Local Network prompt still needs a real check with the PC.
2. What the sandbox takes away, and how the app says so instead of failing:
   - **Whole page, Auto**: scrolling for the user needs Accessibility (synthetic scroll
     events), which a sandboxed app can't get. **By hand** stays and becomes Whole page's only
     way.
   - **The built-in updater**: off, since the App Store updates. About says "Updated by the
     App Store".
   - **Clipboard history, click to paste**: it needs Accessibility. A click copies, as it does
     today without that permission.
   - Check everything else and list it: hotkeys (Carbon), the overlay above full-screen apps,
     login item (SMAppService), Vision OCR, printing, the share sheet, drag and drop from the
     card.
   - The history's reader process (`Skyshot --read-helper`, src/mac/ocr.rs, since 6ed1263):
     check that the same binary, started by the sandboxed app, runs under its own app-sandbox
     entitlement and reads (log "reader process there true" with `SKYSHOT_VISION_TEST=1`), and
     that reading falls back to the app's own process when the reader cannot be started.
3. Signing and packaging: an "Apple Distribution" certificate, a "Mac Installer Distribution"
   certificate and a Mac App Store provisioning profile. The `.app` is signed with the
   entitlements, `productbuild` makes a signed `.pkg`, and Transporter (or
   `xcrun altool --upload-app`) sends it to App Store Connect. The trial build needs none of
   this: it is signed ad hoc with the same entitlements and run locally.
4. TestFlight builds for the owner's Mac before every submission.

**The Windows session** (the store page and the checks):
- The App Store texts (name, subtitle, description, What's new, keywords, support and privacy
  URLs) in the same voice as `packaging/msix/store-listing.md`, and
  `packaging/macappstore/listing.md` for them.
- Screenshots at 2880 x 1800 (or 2560 x 1600), with the same made-up chart as the other
  stores, from Codex or Skyshot's own self-test renders.
- App Privacy: "Data not collected".
- Export compliance: Devices uses standard encryption between the user's own computers. Answer
  Apple's questions from that, and set `ITSAppUsesNonExemptEncryption` to match.
- Age rating 4+, category Productivity (second: Photo & Video).

## Trial results (13 Dec 2026)

**Works in the sandbox:**
- hotkeys, and every capture kind including Delay and the quick captures;
- MP4, a delayed MP4, GIF and Trim;
- the card flight and Mark up from the card;
- pins;
- the clipboard history and its Vision search;
- text recognition and sounds;
- Settings, presets and the live preview, and the welcome without Accessibility;
- the login item (SMAppService);
- Pictures as the default folder, and a picked folder kept across relaunches (a bookmark);
- Devices between two copies.

**Works differently:**
- a click in the history copies instead of pasting;
- Whole page is By hand only;
- a pinch on a pin works only while Skyshot is active;
- About says "Updated by the App Store".

**Blockers before a real submission:**
1. By hand uses event taps for its click, Enter and Esc, and those need Accessibility. It must
   take its own Done and Cancel clicks and keys as a non-activating key panel, while the page
   still scrolls under the pointer.
2. Add `com.apple.security.print`. Printing worked once it was added.
3. An App Store id for the "Open Store" chip. Until then the chip is hidden.
4. Reveal in Finder and System Settings links should go through NSWorkspace, not /usr/bin/open.
5. With the real bundle id, the GitHub copy and the store copy share hotkeys if both run. The
   store build's welcome says so.

**Not yet checked:**
- the overlay above full-screen apps;
- dragging from the card;
- the Local Network prompt with the PC;
- a picked folder outside Pictures.

**Estimate:** about 1 day of Mac code. Then about 1 day of signing and packaging once the
owner is enrolled. Then Apple's review, 1 to 3 days.

## Review: what Apple looks at most

- Sandbox and only the entitlements that are used (guideline 2.4.5).
- No self-updating or downloading code (2.4.5, 2.5.2): the updater must be gone, not hidden.
- Every permission prompt says why in plain words, and the app works without the permission
  where it can (5.1.1).
- Launch at login only after the user turns it on (2.4.5). The welcome's switch does that.
- Nothing in the app points to buying elsewhere (3.1.1). The store build's About links to
  GitHub for the source, but not for a "free download".

## Order

1. Trial sandbox build and its table: what works, what doesn't, and why (Mac session). No
   Apple account needed.
2. The owner looks at the table and decides on the 99 USD membership.
3. Enrolment, agreements, name.
4. The store build for real: signing, `.pkg`, TestFlight. The owner tries it.
5. The store page, screenshots, privacy, export answers.
6. The owner clicks Submit for Review. Apple usually answers within 1 to 3 days.

Each later release: the Mac session builds and uploads the store `.pkg` with the GitHub zip,
the Windows session writes What's new, and the owner submits.
