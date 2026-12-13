<p align="center">
  <img src="site/assets/icon-192.png" width="96" alt="Skyshot logo">
</p>

<h1 align="center">Skyshot</h1>

<p align="center">
  <b>Fast screenshots and screen recording for Windows and macOS.</b><br>
  A free, open-source tray tool: press one key, drag, mark it up, copy or save.<br>
  The aim: the fastest and most capable screenshot tool there is.
</p>

<p align="center">
  <a href="https://zoranmod.github.io/skyshot/"><img alt="Website" src="https://img.shields.io/badge/website-zoranmod.github.io%2Fskyshot-8fb8ff"></a>
  <a href="../../releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/zoranmod/skyshot?label=download"></a>
  <a href="../../releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/zoranmod/skyshot/total?label=downloads"></a>
  <a href="LICENSE"><img alt="License: GPL v3" src="https://img.shields.io/badge/license-GPLv3-blue"></a>
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4">
  <img alt="macOS 26 or later" src="https://img.shields.io/badge/macOS-26%2B-555555">
</p>

<p align="center">
  <img src="site/assets/panel.webp" width="300" alt="The Skyshot tray panel on Windows">
  &nbsp;
  <img src="site/assets/panel-mac.webp" width="300" alt="The Skyshot panel on a Mac">
</p>

<p align="center">
  <a href="https://zoranmod.github.io/skyshot/"><b>Website and release film</b></a>
</p>

---

Fast screenshots and screen recording for Windows 10 and 11 and for macOS, in one small program
(under 4 MB) that sits in the tray (the menu bar on a Mac). Press Print Screen, drag over what you
want, mark it up, and copy or save.

Free and open source (GPL-3.0). No account, no upload: your pictures and recordings stay on your
computer. On the network Skyshot asks GitHub, when it starts and once a day, whether there is a
newer version, and when there is, what is new in it (nothing about you is sent, and Settings has a switch for it). Only if you put
your computers in a group under Devices does it also talk to them, directly and sealed, on your
local network: then the text you copy and the screenshots you copy with Skyshot go to them (each
has its own switch). Saved files and recordings are never sent.

## Install

Download **Skyshot-Setup.exe** from the [latest release](https://github.com/zoranmod/skyshot/releases/latest)
and open it. It installs into Program Files, adds a Start menu entry and starts with Windows.

Or get it from the [Microsoft Store](https://apps.microsoft.com/detail/9PN854VZW66S): no warning when it is installed, and the Store
keeps it up to date. It is free in the Store for now; the download here stays free.

Windows may show a blue "Windows protected your PC" notice, because the program is not signed
with a paid certificate. Choose **More info**, then **Run anyway**.

Prefer not to install? `skyshot.exe` from the same release runs as it is, from any folder. For a fully portable copy (on a USB stick, nothing left on the PC) take `Skyshot-portable.zip`: the settings, history, screenshots and recordings stay in the "Skyshot data" folder beside the program.

To remove it: Settings > Apps > Installed apps > Skyshot > Uninstall, or **Uninstall** in
Skyshot's Settings > About. Your screenshots and recordings stay where they are.

If another screenshot tool (Lightshot, for example) already uses Print Screen, close it first or
give Skyshot other shortcuts in Settings > Shortcuts.

### On a Mac

Download **Skyshot-mac.zip** from the [latest release](https://github.com/zoranmod/skyshot/releases/latest),
and open **Skyshot** from it: it offers to install itself into Applications. It needs an Apple
Silicon Mac with macOS 26 or later.

The app is not signed with an Apple Developer ID, so the first time macOS refuses to open it:
open System Settings > Privacy & Security, scroll down, and choose **Open Anyway**. The welcome
then helps with the permissions, each with a button to its page in System Settings and a check
mark once it is given: **Screen & System Audio Recording** (needed), **Accessibility** (for
scrolling capture) and **Paste from Other Apps** (for sharing what you copy between your
computers). One given while Skyshot runs may count only after a restart: the welcome says so and
has a **Restart** button.

Everything below works the same, with these keys instead: Option+Shift+4 captures an area,
Option+Shift+3 saves the full screen, Option+Shift+5 records video, Option+Shift+V opens the
clipboard history, Option+Shift+T copies text from an area, and Cmd takes the place of Ctrl.
Text is read by macOS's own text recognition, which has no Bosnian or Croatian: small print may
lose some of its č, ć, ž, š and đ. A click on the feather in the menu bar
captures; a right click opens the panel, where Cmd+, opens Settings. A click in the clipboard
history pastes when Skyshot is allowed under **Accessibility** (as for scrolling capture);
without it, a click copies and you paste with Cmd+V.

To remove it, turn off **Start at login** in Settings > General, quit Skyshot and move it from
Applications to the Bin.

## What it does

<p align="center">
  <img src="site/assets/toolbar.webp" width="720" alt="The toolbar below a selection of a made-up contour chart, with Backdrop's row open: eight grounds with the pointer on Dusk, and the Medium margin.">
</p>

Rest on a tool to open its row; Backdrop, Whole page and the three red commands (Delay capture, Record video, Record GIF) open their choices the same way. Find every toolbar command on the [website](https://zoranmod.github.io/skyshot/#toolbar).

<p align="center">
  <img src="site/assets/ring.webp" width="720" alt="The compact ring over a made-up contour chart. Beside the command ring, Mark up's arc of drawing tools is open with Shapes chosen, and an outer arc offers the shapes, six colours and the size.">
</p>

**Delay capture** waits while you open a menu in another program: point at the red stopwatch and choose 3, 5 or 10 seconds, or the red dot **Now**. At zero the same area is taken again, with your marks still on it, and the menu is back. Record video and Record GIF have the same seconds. The countdown is **Big bang**, **Follows the menu** or **Edge line**, as you choose in Settings > Appearance.

<p align="center">
  <img src="site/assets/delay.webp" width="355" alt="The ring with tools over a made-up contour chart. Delay capture's seconds are open: the pointer rests on 3, with 5 s and 10 s above and the red dot Now below.">
  <img src="site/assets/countdown.webp" width="355" alt="The Big bang countdown at 2: a dark core inside red rings, beside the corner of the selection on a made-up contour chart.">
</p>

**Whole page** scrolls a page by itself (**Auto**), or choose **By hand** and scroll it yourself, as slowly as you like: a small capsule shows how tall the picture has become, and Done or Enter finishes. **Backdrop** puts the picture on a soft gradient, a plain colour or a see-through ground, with a margin, rounded corners and a shadow.

<p align="center">
  <img src="site/assets/whole-page.webp" width="355" alt="The By hand capsule over a made-up contour chart, with the Whole page icon, 1 270 px so far, and Done.">
  <img src="site/assets/backdrop.webp" width="355" alt="A made-up contour chart with rounded corners and a soft shadow, on a violet-to-blue gradient backdrop.">
</p>

On first launch, **How should the menu look?** previews Toolbar, Ring with tools and Compact ring together. **Settings > Presets** sets the whole menu with one click: **Calm**, **Premium** or **Compact**. On **Settings > Appearance** a live preview beside the window shows the real menu as you set it: each menu keeps its own settings, **Menu size** goes from 50% to 150%, and **Graduated sizes** makes the tools a step smaller than the commands.

<p align="center">
  <img src="site/assets/welcome.webp" width="355" alt="How should the menu look? The welcome page previews Toolbar, Ring with tools and Compact ring, with Look, See-through and Favourite under the pointer below them.">
  <img src="site/assets/presets.webp" width="355" alt="Settings, Presets: three cards, Calm (Toolbar, Edge line), Premium (Ring with tools, Big bang, chosen) and Compact (Compact ring, Follows the menu).">
</p>

<p align="center">
  <img src="site/assets/settings.webp" width="720" alt="Settings, Appearance, with the Live preview beside it. Ring with tools, Menu size 100 %, the Big bang countdown and Graduated sizes are chosen; the preview shows the ring with tools over a made-up page.">
</p>

Open the spectrum dot for twelve colours and your Recent inks. **Pick from screen** samples a pixel with a loupe. **Custom** gives you a hue ring and five tones. The chosen custom colour appears inside the dot.

<p align="center">
  <img src="site/assets/colours.webp" width="620" alt="Twelve colour swatches, Recent inks, Pick from screen and Custom in the open colour panel.">
</p>

Draw an arrow and the icon ring returns beside the mark. Copy the selection, pin it above your windows or find it again in clipboard history, where you can search it and **Mark up** it again.

<p align="center">
  <img src="site/assets/markup.webp" width="420" alt="A red arrow drawn on a made-up contour chart. The ring with tools has returned beside its tip, with 880 × 530 and Click to hide in the middle.">
  <img src="site/assets/history.webp" width="270" alt="Clipboard history with its search field and the Text and Pictures pills. The list holds a pinned made-up IBAN, two screenshots with Mark up buttons, a link and a build command.">
</p>

| | |
|---|---|
| **Round menu** | Settings > Appearance: the toolbar, or a ring around the pointer with every command (Ring with tools, the drawing tools in an inner band; or Compact ring, where Mark up opens them). Move towards a command and it lights up; click, or let go of a button you pressed on the ring. A tool opens one more ring with its variants, the colours and the size. Right-click brings the ring back with the tool you use ready. Glass or Halo look; the far side of the ring (and of the toolbar) goes see-through as you choose; names on the ring, shortcuts in the middle, your favourite under the pointer, or the most used first. |
| **Capture an area** | Print Screen, then drag. A click without dragging takes the window under the mouse. Drag with the middle mouse button, or with Ctrl held (Cmd on a Mac), and the area is copied the moment you let go. A magnifier beside the pointer shows the pixels around it, where it is and its colour (C copies the colour). Clicked the tray icon by mistake? Click the same spot again and the capture closes. |
| **Mark it up** | Arrow, rectangle, text, numbered steps (1, 2, 3...) and blur. A slider (or the mouse wheel) sets the size, a palette the colour. Anything already placed can be selected, moved, reshaped, recoloured or deleted, and it all travels with the frame when you move it. |
| **Mark up again** | A screenshot in the clipboard history, the card in the corner and a pinned picture each have **Mark up**: the picture opens in the capture with every tool ready and its frame as it was, so what you copy or save is the whole picture with the new marks, at its full size even when it is larger than your screen. |
| **Copy or save** | Ctrl+C copies, Ctrl+S saves a lossless PNG as `Screenshot 1.png`, `Screenshot 2.png`, ... in your folder. |
| **Delay capture** | Ctrl+D (Cmd+D on a Mac) on a selection, or point at the red stopwatch: after 3, 5 or 10 s, the screen live meanwhile, the same area is taken again with the marks you had drawn, and the menu is back over it: copy, save, pin or mark it up. **Now**, the red dot, takes it again at once. A click on the countdown cancels; Esc does not, because the keyboard belongs to the other program meanwhile. Record video and Record GIF have the same seconds (a plain click still starts at once); after the countdown the recording control takes its place, and once the recording is stopped and saved, the menu is back over the area. The countdown is never in the picture or the recording. |
| **Countdowns** | Settings > Appearance, Countdown: **Big bang** (a dense red core that strains outward more each second and bursts back), **Follows the menu** (the menu shrinks into a small ring or capsule with a red line that drains) or **Edge line** (the outline of the area drains, with the seconds at a corner). |
| **Quick captures** | Alt+Shift+Print Screen (Option+Shift+R on a Mac) takes the area of your last capture again, as the screen is now. Alt+Print Screen (Option+Shift+W on a Mac) takes the window in front. Both are copied at once, with no overlay. |
| **Thumbnail** | After a capture its small picture flies into the corner of the screen and waits there for a few seconds: mark it up, copy it again, save it, or click it to pin it. Swipe it to the right to send it away. It follows the switch for the notes in Settings. |
| **Print** | Ctrl+P on a selection (or the printer on the toolbar, on a pinned picture and on the corner card) opens Skyshot's own print window: the sheet as it will print, the printer, fit to the page, fill the page or actual size, portrait or landscape, copies, colour or black and white. |
| **Full screen** | Shift+Print Screen saves the whole screen straight to your folder. |
| **Whole page** | Scrolling capture (Ctrl+L): select the visible part of a page and Skyshot scrolls it to the end and joins it into one tall picture. Esc stops early. Point at Whole page and choose **By hand** to scroll the page yourself instead (wheel, scroll bar or keys), as slowly as you like: Skyshot joins what passes, and scrolling back up or pausing adds nothing twice. A small capsule shows the height so far, a click anywhere or Enter finishes, Esc cancels. Where rows repeat, it asks you to scroll back a bit rather than guess. |
| **Record video** | Ctrl+Print Screen, then drag: recording starts at once. MP4 (H.264, 30 fps) with pause and stop, or an animated GIF. On a selection, Record video and Record GIF also start after 3, 5 or 10 seconds. |
| **Trim a recording** | When a video or a GIF is saved, its card in the corner has **Trim**: drag two handles over the part to keep and save it as a new file beside the recording. Nothing is encoded again, so the picture stays exactly as it was recorded; the recording itself stays too. MP4 (to the second) and GIF (to the frame). |
| **Save as PDF** | Ctrl+Shift+P (Cmd+Shift+P on a Mac) saves the screenshot as a one-page PDF. The PDF holds the picture, not its text: to get the words, use **Copy text**. |
| **Blur a shape** | The hide tool's third kind: draw around a face or a signature by hand and only that shape is blurred; it moves and resizes as any blur. |
| **Backdrop** | Ctrl+B (Cmd+B on a Mac) on a selection, or the Backdrop command: six soft gradients, a plain colour or a transparent ground around the picture, three margins, rounded corners and a shadow, shown live before you copy or save. Pointing at it shows the choices. |
| **Shadow on clicked windows** | A switch in Settings > Capture, off until you turn it on: a window you capture with a click keeps its rounded corners and gets a soft shadow on a see-through background, ready to paste into a document or a slide. |
| **Hide private details** | Ctrl+H (Cmd+H on a Mac) on a selection, or the struck-through eye beside Undo: every e-mail address, phone number, card number and IBAN in it gets a strong blur. Each blur can be moved, resized or deleted; the same button (now an open eye) shows them all again. The text is read on your computer; nothing is sent. |
| **Freeform area** | Hold Alt (Option on a Mac) while you drag, or choose **Freeform area** in the panel (Ctrl+Alt+Print Screen, Option+Shift+F on a Mac), and draw around what you want. Outside the line the picture is see-through: a PNG keeps it so, programs that take only a plain picture get white there, and so do a PDF and paper. The shape moves and resizes like any selection; take hold of its line and pull to change the shape (the line bends smoothly around where you pull). Hold Shift while drawing for a straight piece; each press of Shift begins the next corner. Pinned, and on the card in the corner, it stays see-through. The right-click menu gives it an edge: none, a white line, or the line and a soft shadow, like a sticker. Everything on the toolbar works on it. |
| **Copy text** | Ctrl+Shift+Print Screen (Option+Shift+T on a Mac), or Ctrl+T on a selection: drag over an area and the text in it is read; a thin line marks each word read. Drag over the words you want (or take them all), then Copy or Enter. It is read on your computer; nothing is sent.<br>On Windows, **Sharper text recognition** (Settings > Capture) reads with the Snipping Tool's engine when it is on the PC. |
| **Pin a screenshot** | Ctrl+F on a selection: it stays above the other windows where it was taken, with its marks. Drag it to move it, drag a corner, turn the wheel or pinch on a touchpad or trackpad to make it larger or smaller (smoothly, sharp again a moment after), double-click or middle-click to close it; its buttons mark it up, print, copy and save it, and one more pins the same picture on another computer of your group. While the pointer is elsewhere it is a little see-through, so you see what lies under it. |
| **Clipboard history** | Win+Alt+V (Option+Shift+V on a Mac): the last 50 things (1 to 1000 in Settings, kept after a restart or not, as you choose): the text you copied and the screenshots Skyshot copied, each with a small picture. A click pastes an entry where you are typing; a right click copies text, or opens a picture to mark it up. Every screenshot has **Mark up** beside its pin. The window can be pinned (it stays open above everything, see-through until the pointer is on it), and so can entries you use often: they stay at the top when the list is cleared. Computers in a group bring each other's list, and its pins, up to date. Two pills at the top, Text and Pictures, choose what the list shows and say how many of each it holds. Type to search: copied text, and screenshots by the words on them (read on your computer; nothing leaves it). |
| **Devices** | Put your computers in a group with a six-digit code: copied text, and screenshots copied with Skyshot, are there on the others. Directly on your network, no account. Tip: to have saved screenshots on your other computers wherever they are, set Skyshot's folder (Settings > Capture) to one that Google Drive, OneDrive, iCloud Drive or Dropbox keeps in step. Click a computer in Devices to rename it (the name is the same on all of them); right-click one to take it out of the group, from any of them. |
| **Tray panel** | Right-click the feather: the six actions with their shortcuts, and Settings. |
| **Updates** | Skyshot looks for a new version once a day (or when you ask) and shows what is new before you update: every version since yours, if you skipped some. The download is checked against its published checksum first. |
| **Settings** | One window with tabs: General, Capture, Presets, Appearance, Shortcuts, Devices and About. Starting with the system, **Sounds** (off until you turn them on: a soft shutter, a tick for each second of a countdown, a chime when a recording starts and is saved), the theme (Dark, Light or OLED), updates, guide lines and the magnifier, where files go and whether to ask each time, your own shortcuts, devices. **Send feedback** in About opens Skyshot's discussions on GitHub. |
| **Presets and live preview** | Settings > Presets: **Calm** (the toolbar, nothing fades), **Premium** (the ring with tools, graduated, the far side fading) or **Compact** (the compact ring that learns what you use). One click sets the menu, its look and size and the countdown; your theme stays. On Settings > Appearance a live preview slides out beside the window: your menu at your size and in your theme over a made-up page, where you can try it; nothing is captured. Each kind of menu keeps its own settings, and **Graduated sizes** makes the tools and what opens from them a step smaller than the commands. |
| **Welcome** | The first start shows a few steps with the things worth choosing; every step that is not needed can be skipped. Settings > About shows it again. |

### Shortcuts

| Keys | |
|---|---|
| Print Screen | Capture an area |
| Shift+Print Screen | Full screen to a file |
| Ctrl+Print Screen | Record video |
| Alt+Shift+Print Screen | The last area again, copied at once |
| Alt+Print Screen | The window in front, copied at once |
| Middle button, or Ctrl+drag | Drag an area and it is copied when you let go |
| Alt+drag, or Ctrl+Alt+Print Screen | Draw a freeform area around what you want |
| Win+Alt+V | Clipboard history |
| Ctrl+Shift+Print Screen | Copy text from an area |
| Ctrl+T | Copy the text in the selection |
| Ctrl+F | Pin the selection above the windows |
| Ctrl+C, Enter | Copy |
| Ctrl+S | Save |
| Ctrl+P | Print |
| Ctrl+Shift+P | Save as PDF |
| Ctrl+H | Hide private details (again: show them) |
| Ctrl+B | Backdrop |
| Ctrl+D | Delay capture |
| Ctrl+R / Ctrl+G | Record MP4 / GIF |
| Ctrl+L | Scrolling capture of a whole page |
| Ctrl+A | Select the full screen |
| Ctrl+Z / Delete | Undo / delete the selected mark |
| Esc | Close |

The global shortcuts can be changed in Settings > Shortcuts: click one and press the new keys.

## Build from source

Needs [Rust](https://rustup.rs) (on Windows with the MSVC toolchain).

```powershell
cargo build --release
```

On Windows the result is `target\release\skyshot.exe`. Copied under the name `Skyshot-Setup.exe`,
the same file offers to install itself when opened. On a Mac, `sh mac/bundle.sh` builds
`target/Skyshot.app`.

## How it is made

Rust, with no UI toolkit: every surface is drawn with [tiny-skia](https://github.com/linebender/tiny-skia)
and shown with plain Win32 on Windows and AppKit on a Mac. The look follows
[Skyfold](https://github.com/zoranmod/skyfold).

- `src/ui/`: what both systems share: the capture overlay with its tools, toolbar and rings, the
  countdowns, Backdrop, the panel, the notes, the recording control, Settings with its live
  preview, the matching for the scrolling capture
- `src/sound.rs`: the sounds, made in code
- `src/glass.rs`, `src/draw.rs`, `src/icon.rs`: the material, shapes and icon
- `src/win/`: Windows: windows, tray, hotkeys, capture, recording (Media Foundation), installer
- `src/mac/`: macOS: windows, menu bar, hotkeys, capture and recording (ScreenCaptureKit)
- `docs/FEATURES.md`: every feature, and where each system stands

## Licence

[GPL-3.0-or-later](LICENSE).
