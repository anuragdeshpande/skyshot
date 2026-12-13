# Skyshot for macOS: handover

This is for whoever starts the macOS version (a new session on the Mac, with no memory of the
work that produced the Windows version). Read it together with the README and the code.

## The parity rule (the owner, 13 Dec 2026)

**Everything the user sees or feels is the same on the Mac as on Windows**: every window,
panel, icon, text, colour, size, spacing, sound, and **every animation and its timing**
(arriving, leaving, sliding, flying, morphing, fading, the countdown, the recording control,
the card, the live preview, the welcome, history, pin, print, By hand). Behaviour, keys and
defaults match too, with the Mac's Cmd in place of Ctrl.

The only differences allowed are the ones the system itself forces or that only exist on one
system: Windows-only features (portable copy, the Snipping Tool text engine, the desktop
right-click entry, the Store's MSIX), Mac-only needs (Screen Recording and Accessibility
permissions, the menu bar instead of the tray, Vision for text), and what the system draws
itself (title bars, native dialogs). Each of those is written in FEATURES as such.

How it is kept:
- A change on one system is not done until the other has it, or a FEATURES row says why it
  cannot. "Not yet" on the Mac column is a to-do, not an answer, and nothing ships with one.
- Motion is shared code wherever it can be (`src/ui`, `ui::anim`). Where a window must move
  through system code, both systems call the same shared timings and curves.
- Every new animation is filmed on both systems and compared before it counts as done.
- Before a release, the Mac session goes through all of Windows' motion and looks against
  the Mac, and reports a table. Nothing is released with a known gap.

## What Skyshot is

A small screenshot and screen-recording tool that sits in the tray. One hotkey freezes the screen,
the user drags over an area (or clicks a window), marks it up, and copies or saves. It replaced
Lightshot for its owner, who uses it many times a day. What matters most to him:

- **It appears instantly.** On Windows the overlay is on screen about 45 ms after the key press,
  and most of that is the system copying the screen. The app stays resident and does nothing while idle.
- **It is small and has no dependencies to install.** One file of about 2 MB.
- **It looks premium**, in the same family as his other app, Skyfold: see-through glass panels over
  a blurred backdrop, hairline strokes, soft shadows, tinted icon tiles, line icons on a 20 x 20
  grid with 1.6 px round strokes. Three themes: Dark, Light, OLED.
- **All text in the app is English**, even though he writes in Bosnian.

## Features to match (behaviour of the Windows version)

- Capture: hotkey, frozen dimmed screen, drag for an area, click to take the window under the mouse
  (the offered window lights up with a hint), full screen with Ctrl+A.
- The frame: resize by its edges and handles; move it by dragging its size label or with the arrow
  keys (Shift: 10 px); everything drawn on it travels along.
- Marks: arrow, rectangle (square corners), text, numbered steps (1, 2, 3; removing one renumbers),
  blur. A size slider from 1 to 30 (also the mouse wheel), five colours plus a palette of 60.
  Any placed mark can be selected, moved, reshaped by its handles, recoloured, resized, deleted;
  text can be reopened for typing. No tool is on when the overlay opens.
- Toolbar: centred under the selection; above it when there is no room below; upright beside it
  (right, or left at the right screen edge) when there is no room above or below; inside the
  selection only as a last resort. Draggable by a grip; back in its place on every new capture.
- Right-click menu in the overlay: Copy, Save, Record video, Record GIF, Scrolling capture, Select
  full screen, Clear selection, Cancel. Actions fire on mouse-up, not mouse-down.
- Output: copy to the clipboard; save as lossless PNG straight into the chosen folder as
  `Screenshot 1.png`, `Screenshot 2.png`, ... (next number after the highest in the folder);
  full screen straight to a file with its own hotkey.
- Recording: MP4 (H.264, 30 fps, no sound) or GIF of the selected area, with a red frame around it
  and a small pill with a clock, pause and stop, neither of which appears in the recording.
  The record hotkey starts recording as soon as the area is chosen. Files are `Recording N.mp4`.
- Scrolling capture: scrolls the page under the selection and stitches the pictures into one.
- Tray panel (right-click on the icon): three actions with editable shortcuts, switches (capture
  the cursor, show a note after copying and saving, keep the selected area position, start with
  the system), theme, folders for screenshots and recordings, install/uninstall, quit.
- Small on-screen notes in the app's own look instead of system notifications; a click opens the
  folder of the file.

## What carries over and what does not

The code is one Windows-only crate today. Roughly:

| File | Status for macOS |
|---|---|
| `src/draw.rs` | Portable. Shapes, icons, marks and their geometry, the themes. Uses only tiny-skia. Note: buffers are BGRA as Windows wants them, so colours swap R and B in `col()`. |
| `src/icon.rs` | Portable (the feather as path data); the `.ico` writer is Windows-only. |
| `src/glass.rs` | `backdrop` and `panel` are portable. `Layer` (a layered-window surface) is Windows-only. |
| `src/config.rs` | Portable except the settings path. Hotkeys are stored as Windows modifier flags and virtual keys. |
| `src/output.rs` | PNG encoding, cropping and file numbering are portable; clipboard and folder picker are Windows-only. |
| `src/scroll.rs` | The stitching (`row_hashes`, `shift`) is portable; sending the wheel and capturing are not. |
| `src/rec.rs` | The GIF loop is nearly portable; MP4 uses Media Foundation; the frame and pill are Win32 windows. |
| `src/overlay.rs` | The largest file. Its logic (selection, tools, toolbar layout, menus, dirty-rectangle redraw) is platform-neutral in spirit but written inside a Win32 window procedure. This is the main refactor. |
| `src/text.rs` | Windows-only (GDI glyph coverage). Needs a Core Text equivalent with the same interface: measure, and draw into a BGRA buffer with real alpha. |
| `src/capture.rs`, `src/flyout.rs`, `src/toast.rs`, `src/setup.rs`, `src/main.rs` | Windows-only as written (GDI capture, Win32 windows, tray, hotkeys, registry, installer). The drawing code inside flyout and toast is portable. |

## Suggested approach

1. **Split first, on a branch, without changing behaviour.** Turn the crate into a workspace:
   a `skyshot-core` library with everything that only needs tiny-skia (drawing, marks, themes,
   glass, layout of toolbar and panel, the overlay's state machine taking abstract input events and
   producing a frame buffer plus actions), and a `skyshot-win` binary holding the Win32 parts.
   The Windows build must keep working and look the same; its self-test renders
   (`--selftest`, `--selftest-menu`, `--selftest-icon`) are the check.
2. **Then `skyshot-mac`**, with the `objc2` family of crates:
   - capture: ScreenCaptureKit (`SCScreenshotManager` on macOS 14+) or `CGDisplayCreateImage`
   - overlay: a borderless `NSWindow` per screen at a level above everything, drawing the core's
     frame buffer; watch for Retina scale (points versus pixels)
   - status item: `NSStatusItem`; the panel as a borderless window (real blur is available through
     `NSVisualEffectView`, but the core's own blur keeps the look identical)
   - hotkeys: Carbon `RegisterEventHotKey` (no permission needed). There is no Print Screen key on
     a Mac keyboard: agree on defaults with the owner before choosing
   - clipboard: `NSPasteboard`; text: Core Text; folder picker: `NSOpenPanel`
   - recording: `SCStream` with `AVAssetWriter` (H.264); excluding the app's own windows from the
     capture is built into ScreenCaptureKit
   - scrolling capture: `CGEventCreateScrollWheelEvent` (needs the Accessibility permission)
   - start at login: `SMAppService`; install: a `.app` bundle (drag to Applications), no installer
3. **Permissions.** Screen Recording is required and the app must explain it on first run.
   Accessibility is only needed for scrolling capture.
4. **Distribution.** Unsigned apps are blocked by Gatekeeper. Sharing with colleagues needs an Apple
   Developer ID and notarization; without it, each user has to allow the app by hand.

Ask the owner before deciding: default shortcuts on the Mac, the minimum macOS version, and
whether he has an Apple Developer account.

## Working rules that held on Windows

- Build and look before claiming: render the UI to PNG files and read them, and test real flows.
- Measure before optimising. The dirty-rectangle redraw (only the changed part of the screen, once
  per frame, composed in the paint handler) is what made dragging smooth; keep that design.
- Keep the code style: short functions, comments in plain English that say why.
- Never commit test renders: they show the owner's screen.
- Releases are published on GitHub only after the owner has tried the build himself.

## Where the port stands (branch `macos`)

The crate is still one crate; the split is by folder, not by workspace, so the Windows files
moved without being rewritten:

- `src/ui/`, `src/draw.rs`, `src/glass.rs`, `src/icon.rs`, `src/output.rs`, `src/config.rs`,
  `src/text.rs`: shared. `ui/overlay.rs` is the overlay without its window (it takes mouse and
  key events and draws into a buffer); `ui/panel.rs`, `ui/note.rs`, `ui/recpill.rs` draw the
  panel, the notes and the recording control; `ui/stitch.rs` lines up scrolled pictures.
- `src/win/`: the Win32 windows, tray, hotkeys, capture, recording, installer.
- `src/mac/`: the same for macOS (AppKit through `objc2`, ScreenCaptureKit, AVFoundation,
  Carbon hotkeys). `mac/bundle.sh` builds `target/Skyshot.app`.

Check both halves from the Mac: `cargo build` and `cargo check --target x86_64-pc-windows-msvc`.
The Windows half was built and tried on Windows after the split (29 Nov 2026): its renders are
the same as 1.1.0 in all three themes, capture, tools, copy, recording and GIF work, and the
scrolling capture now uses the same shared matching as the Mac. The installer was not run.

Renders that need no permission and show nobody's screen (a made-up desktop behind them):
`skyshot --selftest f.png`, `--selftest-menu`, `--selftest-note`, `--selftest-pill`.
`SKYSHOT_LIVE_TEST=folder` runs through the real windows and saves a picture after each step.
Every test switch (`SKYSHOT_..._TEST`, `SKYSHOT_UPDATE_URL`, `SKYSHOT_PASTEBOARD`,
`SKYSHOT_INSTALL_DIR`, `SKYSHOT_SHOW_ALL` and the like) works only when `SKYSHOT_TESTS=1` is set as
well (`test_mode`/`test_env` in src/mac/mod.rs); an ordinary run ignores them, and its log never
holds a picture of the screen.
A build opened from `target/` is outside Applications, so it shows the installer window first:
start test runs with `SKYSHOT_NO_SETUP=1`. `SKYSHOT_INSTALL_DIR=folder` with
`SKYSHOT_SETUP_TEST=folder` installs into that folder by itself and saves a picture of each page.
The updater is tried on a copy of the app in a test folder: `SKYSHOT_UPDATE_URL=file://answer.json`
(a made-up answer of GitHub's, whose download address may then be a `file://` zip) with
`SKYSHOT_UPDATE_TEST=folder` (answers the window by itself; `SKYSHOT_UPDATE_ANSWER=later`,
`SKYSHOT_UPDATE_RESTART=1` for the real restart). Releases must be signed with the same
certificate as the copies people run ("Skyshot Local Signing" on the owner's Mac), or those
copies refuse the update.

Decided with the owner: shortcuts Option+Shift+4 / 3 / 5; macOS 26 or later; no Developer ID yet
(ad hoc signature: after every rebuild macOS wants the Screen Recording permission given again).
On a Mac the overlay covers the screen the mouse is on, not all screens at once.
