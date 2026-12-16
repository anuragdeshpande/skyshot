# Mac: what is left of the speed and weight audit

The audit of speed and weight (16 Dec 2026) measured Windows with a test that repeats every
action many times and then weighs Skyshot at rest (`--selftest-repeat`, src/win/repeat.rs, in a
build with `--features measure`). What it found in the shared code is fixed there and reaches the
Mac with no copy, only a look. What follows needs Mac host code (`src/mac`), so the Mac session
does it.

## Shared, fixed for both (only a look on the Mac)

- **Devices rests.** `sync`'s listener looked for a connection every 150 ms and its announcer
  every 400 ms, for as long as the computer is in a group: about 10 wake-ups a second, all day.
  Now the listener sleeps in `accept`, the announcer until its next round (3 s) or a packet, and
  the pinger until its next ping; a stop wakes them with a datagram and a connection of its own
  (`sync::wake`), so they still end at once (`a_stop_ends_the_sleeping_threads_at_once`). The
  pinger of a stopped run lingered up to 10 s (each Devices window opened and closed left one
  for that long); it ends at the stop now. Check on the Mac: Devices, Add device, joining, and
  that the Mac's own threads of a group show no wake-ups at rest (Activity Monitor, or
  `SKYSHOT_WEIGHT_TEST`).
- **The helpers that draw rows end at rest, on Windows.** `glass::helpers` started one thread
  per core but one and kept them for good (15 on a 16-core PC, from the first overlay on). On
  Windows they end after 30 s without work (`REST`), and `glass::wake_helpers()` starts them
  again as the screen is taken for a window's glass (win/capture.rs `capture_rect`), so the
  first frame finds them there: a whole 4K frame at 200 % takes 1.7 ms after 31 s of rest both
  before and after this (`a_frame_after_rest`). On the Mac they stay as they were (FEATURES says
  "the glass pool's threads stay by choice"), until the Mac session decides otherwise.
- **PNG packed a band of rows at a time** (`output::encode_rows`): no second copy of the whole
  picture in RGB, nor of the packed data (about 30 MB less at 4K, and 25 ms instead of 54 for a
  4K picture on Windows; the same pixels).
- **Marks drawn on the part of the picture that holds them** (`output::crop`, `marked_part`):
  not on a copy of the whole screen. The same pixels to the last one (a test compares every kind
  of mark at the edges with the old way). On a Mac with two screens this was a copy of both.
- **The history's reader sleeps** between pictures instead of looking every 20 ms.

## Mac host code

| Where | What to do |
|---|---|
| mac/overlay.rs Copy (about line 1020: `let keep = config::get().toasts.then(\|\| img.clone())`) and mac/quick.rs (about line 119: `let keep = img.clone()`) | The card's picture is a full copy of the picture that goes to the clipboard history (33 MB at 4K, made on the main thread before the overlay goes). Windows now shares one `Arc<Image>` between `copy_out` and the card (win/overlay.rs `copy_out(impl Into<Arc<Image>>)`, win/thumb.rs `Thumb::img: Arc<Image>`, `thumb::show(impl Into<Arc<Image>>)`). Do the same: the card keeps an `Arc`, and Pin, Print and Mark up take the picture with `Arc::unwrap_or_clone`. |
| mac/thumb.rs Copy, Save, drag, Pin (about lines 532, 564, 590, 612, 629, 840: `t.img.clone()`) | Each of these copies the whole picture to use it once. With `img: Arc<Image>` they become a count up. |
| mac: a repeat test | Windows has `--selftest-repeat` (every action 100 to 300 times in a window station of its own, then 110 s at rest with each thread's wake-ups). The Mac's `SKYSHOT_WEIGHT_TEST` does one day's work: worth repeating each action 100 times there too (overlay with toolbar and ring, Copy, Save, Pin, the card, pins, history, Settings with the live preview, Devices, notes, the tray menu, a countdown, a short recording), reading the process's threads, memory and mach ports between rounds. On Windows nothing grew per round. |
| mac/capture.rs, wherever the Mac takes the screen for an overlay or a window's glass | If the Mac is to rest with fewer threads too: call `crate::glass::wake_helpers()` there (it returns at once), measure `a_frame_after_rest` and `menu_open_frame_time` on the Mac, and only then let `REST` in src/glass.rs hold for the Mac as well (it is `None` there now). On an M-series Mac that is 7 to 11 threads fewer at rest. |
| mac/settings.rs, opening | Windows drew the window and the live preview's first picture (about 9 and 10 ms, text and glass made the first time) in one call before the window showed, though that first frame is at alpha 0 as the window fades in. It now draws the preview from the second frame, the first in which any of it shows (win/settings.rs `render_first`; not with less motion, where the window is there whole at once): Settings is on the screen in 10.5 ms instead of 21.8, the same look. Worth the same on the Mac, if its first frame is as slow. |
| mac: timers at rest | Windows' main thread does not wake at rest. Check that no `NSTimer` or display link is left running when every window is closed (the ring's frames, the card, the history's 120 ms look, Devices' 500 ms tick, Settings' preview). |
