# Skyshot 1.6: a slim panel, a Settings window, a first-run welcome, motion

Draft by the Windows session, 29 Nov 2026, reviewed by the Mac session the same day (its notes are
in, marked "Mac").
The owner asked for "maximum polish": the right-click panel keeps only what Skyshot does, the
settings move into a window of their own, a first run walks people through the few choices
that matter (everything that is not needed can be skipped), and the program moves gracefully.
The look stays Skyfold's glass; every picture is shared code in `src/ui`, every window is each
system's own, as with Devices and the history.

## 1. The panel (right click on the tray / menu bar icon)

From top to bottom:

- Header: the feather, "Skyshot", "Screenshots and screen recording" (as now).
- The four actions with their shortcut chips: Capture area, Full screen, Record video,
  Clipboard history. The chips only show the shortcut here; they are changed in Settings.
- One status row, only while this computer is in a group: a dot and "Devices · 1 connected"
  (or "· not connected"). A click opens Settings on its Devices tab.
- Footer: "Skyshot 1.6.0" at the left, then **Settings** (gear icon) and **Quit**.

Everything else (switches, theme, folders, Install/Uninstall, Check now) leaves the panel. The
panel is about half as tall and does not grow with new features.

## 2. The Settings window

A glass window like Devices, about 640 x 460 (design units), opened from the panel, from the
welcome, and by opening Skyshot a second time. It remembers its last tab. It can be moved by
its header and closes with Esc or its x; it does not close when it loses focus (it is a
window, not a menu). Mac: ⌘, opens it while the panel is open, ⌘W and Esc close it.

Left: a column of tabs, each an icon and a word; the chosen one lit in the accent colour.
Right: the tab's content, in the same cards and rows as the panel has today.

| Tab | Content |
|---|---|
| **General** | Start with Windows / Start at login (Mac: when Login Items needs the user's approval, the row says "Allow in Login Items" under it, with a button for that page); Theme (Dark, Light, OLED, the segmented control); Show a note after copying and saving; Check for updates, with Check now and the last-checked line |
| **Capture** | Guide lines while choosing an area (new switch, `config.guides`); Capture the cursor in screenshots; Keep the selected area position; Ask where to save each file; Screenshots folder and Recordings folder (Change, open) |
| **Shortcuts** | The four shortcuts as rows with their key chips; a click on a chip waits for new keys (as the panel does now); "Reset to defaults" |
| **Devices** | What the Devices window shows today: the computers, Add device / Join a group / Leave group, the two sharing switches. The Devices window itself goes; its pages (code, join) show inside this tab |
| **About** | The feather, version, "Up to date · 5 min ago"; Install / Uninstall (Windows only, as now in the panel; Mac: "Show in Finder" and the version with its signature); a short line on what goes over the network (GitHub for updates; your own computers, only in a group); links: GitHub page, release notes, licence (GPL-3.0); "Show the welcome again" |

Shared: `src/ui/settings.rs` (layout, items, picture, as panel.rs and devices.rs are), the
Devices content moved from `src/ui/devices.rs` into a function the tab calls. Own:
`src/win/settings.rs`, `src/mac/settings.rs` (window, mouse, keys, folder pickers).

## 3. The first-run welcome

On a Mac it comes after the existing "Install into Applications" window, not instead of it: the
first start from Downloads shows that window, the copy in Applications then shows the welcome.
Shown once, on the first start after a fresh install (no `config.json` yet; an update from an
older version does not show it, it gets "What's new" in the release notes instead), and again
from Settings > About. A window of about 560 x 420 in the glass look.

Each step: an illustration at the top (moving, see 4), a title, one or two lines, its
controls, and a footer with step dots, **Back**, **Skip** (only on steps that may be skipped)
and the coloured **Next** / **Done**. Esc closes the welcome as Skip would; nothing a skipped
step offers is lost: it is all in Settings.

1. **Welcome.** The feather draws itself in, then "Skyshot", one line on what it does, and
   the main shortcut as a large key chip (PrtSc on Windows, Option+Shift+4 on a Mac).
   Button "Try it now": the welcome steps aside, the overlay opens; after a copy, a save or
   Esc the welcome comes back on the next step.
2. **Make it yours.** Start with Windows / at login (on); Theme, three small previews of the
   panel in Dark, Light, OLED, the chosen one lifted; Screenshots folder.
3. **Permissions (Mac only).** Screen Recording (needed), Accessibility (for scrolling
   capture), Paste from Other Apps (for sharing what you copy). Each row: what it is for, an
   "Open System Settings" button for its page, and a mark that turns into a green check by
   itself when it is granted (looked at once a second, without asking anything:
   CGPreflightScreenCaptureAccess, AXIsProcessTrusted, NSPasteboard.accessBehavior). Screen
   Recording and Paste from Other Apps often count only after Skyshot starts again, so their
   rows have a third state, "Granted: restart Skyshot", with a Restart button (the row's state
   in the shared View: Needs, Granted, NeedsRestart). Local Network cannot be read, so it is
   not a row: macOS asks for it by itself at the first connection. Screen Recording cannot be
   skipped past without a word: Next then says "Skyshot cannot capture without it" and goes on.
4. **Extras.** "Use Skyshot on more than one computer?": Set up now (opens the Devices tab
   after the welcome) / Not now. "Check for updates" switch (on), with the line on what is
   sent. Guide lines switch (on), with a small moving picture of them.
5. **Ready.** "Skyshot is in the tray / menu bar", a picture pointing at it, the four
   shortcuts as a list, Done.

Shared: `src/ui/welcome.rs` (pages, items, picture, the illustrations). Own: the window, the
permission checks (Mac), "Try it now".

## 4. Motion

One small shared helper, `src/ui/anim.rs`: easing curves (ease-out cubic for things arriving,
ease-in-out for things moving, a light spring with a little overshoot for marks that pop) and
a `Tween` (from, to, start, duration) that says its value at a moment. A window that has
something moving asks its system for frames (a 60 Hz timer) only while something moves, and
stops when all is still: no cost at rest.

What moves (durations short; nothing waits on an animation):

| What | How | Time |
|---|---|---|
| Panel, Settings, welcome, history, Devices, update, installer, Print, Trim and Pick windows opening | fade in and rise 8 units (`anim::ARRIVE_S`, `anim::RISE`) | 160 ms, ease-out |
| The same closed by the user (and a pin or the corner card closed with its X) | fade out from where it is, taking no clicks | 110 ms (`anim::LEAVE_S`) |
| Switches | the knob slides, the track's colour crosses over | 140 ms |
| Hover on rows, chips and buttons | the highlight fades in, and the one the pointer left fades out | 90 ms in (`anim::HOVER_IN`), 120 ms out (`anim::HOVER_OUT`) |
| A button held down | a firmer tile at once, easing back to its hover once let go | at once, 90 ms back (`anim::Press`) |
| Settings tabs, Devices' pages | the content cross-fades, sliding 8 units | 180 ms (`anim::SWAP_S`) |
| Welcome steps | slide 24 units in the direction of travel, with a fade | 220 ms |
| Welcome step dots | the current dot stretches into a pill | 200 ms |
| Check marks (permission granted, update found, copied) | pop from 60 % with a light overshoot | 260 ms |
| Welcome illustrations | step 1: the feather's outline is drawn, then filled; step 4: guide lines follow a pointer that wanders; step 5: the tray icon pulses once | loops of 2–4 s, gentle |
| Notes (toasts) | as now: slide up and fade | — |

When the system asks for less motion (Windows: client area animations off; macOS: Reduce
Motion, NSWorkspace.accessibilityDisplayShouldReduceMotion; the Mac's 60 Hz timer is an
NSTimer in the common modes, as the history's), everything appears at once: windows, steps and switches without movement.

Nothing travels then, and almost everything is at once. A few short fades stay, because a
change in one frame would be harder to follow than a fade that does not move (all tested in
`less_motion_keeps_only_its_few_short_fades` and the tests beside each):

- the round menu dissolves in and out in 130 ms instead of drawing itself;
- the countdown's Big bang becomes Follows the menu, whose two 110 ms fades stay;
- the chip of something done ("Copied") shows and fades where it stands, without its pulse;
- the pin's rest fade is one step.

Cancelling the capture overlay is at once, as are windows closing, hover highlights, the
history's rows and everything else.

Where one surface has its own number it says so beside it (Print's preview moves over 220 ms;
the welcome's steps slide 24 units; the overlay's toolbar and ring keep their own travel times):
the table above is what every other one takes from `src/ui/anim.rs`. The Mac matches these
numbers by drawing with the same helpers, not with AppKit's own easeOut.

The overlay itself stays as fast as it is: no animation when it opens (it must feel instant),
only the toolbar may fade in after the selection is made (120 ms).

The guide lines (already in, after 1.5.0) redraw the whole screen while they move: about 3 ms a
frame on Windows at 2560 x 1440. Mac: to be measured on a Retina screen (3024 x 1964) before
they ship; if too slow, only bands around the lines are redrawn.

## 5. Not in 1.6

The presentation page on GitHub and the video come after this, once the new look is there to
show. Saved files are not shared (owner's decision).

## 6. Order of work

1. `ui/anim.rs` and the switch, hover and window motion (shared), used first by the panel.
2. The slim panel and the Settings window (shared picture; Windows window, Mac window).
3. The welcome (shared picture; each system's window; Mac permissions).
4. Polish pass on both systems together; then the release notes and the page.

Each step ends with both builds green, the pictures of every page in the three themes looked
at, and the owner trying it before the next.
