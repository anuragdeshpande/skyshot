# Mac: what is left of the animation audit

The outside audit of every animation (ideas/audit-anim/REPORT.md, on commit 9f3e6a0, 15 Dec
2026) was worked through on Windows and in the shared code. What follows needs Mac host code
(`src/mac`), so the Mac session does it. Each item says what Windows does now, where, and what
the Mac should do so that the two match (docs/MAC-PORT.md: Mac = Windows in look, timing and
behaviour).

Shared code changed with it and needs no Mac copy, only a look: the readable words
(`draw::quiet`, V01-V12), `ui::thumb::settle_at` (C01: a released swipe settles at once with less
motion), the steady recording dot (R02), `anim::to_and_fro` (D11: bars stand still with less
motion), the peer badge's middle ellipsis (V14), Devices' sharing switches (D05, see below),
the history window's pin pulse (H07, see below).

New shared helpers for the items below: `ui::history::{flash_over, row_in_view, total,
cleared_any, CLEARED, window_pinned, hush_pin}`, `ui::recpill::button_at_xy`,
`ui::note::held_at`.

Already done on the Mac (8240dd7): H01, H03 (pinned history), P01, O01. Done on the Mac after the audit (16 Dec 2026, see FEATURES): H02, H04, H05, H07, H09, H12, H13, H14, P02, P03, P04, P07, W01-W06, W12, W07, W10, D05, D10, D11, D12, R01, N01. Already so on the Mac: C02 (mac/thumb.rs rechecks `may_show` on landing), P05 (the pin's rest snaps with less motion).

## History

| Id | Where | What to do |
|---|---|---|
| H02 | mac/history.rs `put_and` (about line 857) and `sign` (about 916) | The window that is not pinned still says "Pasted" in the chip at the click, before `paste_keys` ran. As win/history.rs now: `sign` only pulses the row (no chip in it); a copy calls `chip_by_pointer("Copied")` at the click; a paste says its word only after `paste_keys` (0.15 s after `held`) knows whether Cmd+V went: "Pasted", else "Copied". Guard with `may_show`. |
| H04 | mac/history.rs `put_and` (`shown`), `sign` | No 380 ms wait with nothing to see: `sign` returns false when `anim::reduced()` or the row is out of sight (`ui::history::row_in_view(&w.view, row)`), so `held` runs at once. |
| H05 | mac/history.rs `Item::RowPin` (about line 380-405) | After a successful pin or unpin: `chip_by_pointer(did.word())` ("Pinned"/"Unpinned"), with less motion too; guarded by `may_show`. |
| H07 | mac/history.rs `Act::PinWindow` (about line 672), `hush` (about 941) | Call `crate::ui::history::window_pinned()` (when `may_show`) and keep frames while `ui::history::animating()`; in `hush` also call `ui::history::hush_pin()` and redraw when it returns true. |
| H09 | mac/history.rs `Item::Clear` (about line 372) | `let had = ui::history::total();` before `history::clear()`; on success and `cleared_any(had, total())` and `may_show`: `chip_by_pointer(CLEARED)`. After the reload and `scroll = 0`, work out the hover again. |
| H12 | mac/history.rs `Item::RowPin` (about line 405) | Set `w.flash` only when `may_show()` and not `anim::reduced()`. |
| H13 | mac/history.rs `said` (about line 646) and the no-keys branch of `put_and` (about 838) | Recheck `may_show()` right before setting `w.flash` (a result that comes after a recording began must not pulse). Keep `said`'s return value. |
| H14 | mac/history.rs `render` (about line 100) | End the flash when `ui::history::flash_over(p)` instead of at `p >= 1.0`, so frames stop with the pulse (420 ms, not 900); with less motion set no flash at all. |
| W02 | mac/history.rs `close` (about line 318) | The 110 ms way out (see "Windows leaving" below), also after the hold of a click. |

## Pins and the card

| Id | Where | What to do |
|---|---|---|
| P02 | mac/thumb.rs (about line 569) and mac/pin.rs `sign_newest` | Windows' `sign_newest(word, by_pointer, click)`: from the card the new pin pulses and "Pinned" shows by the pointer, with the quiet click. |
| P03 | mac/overlay.rs (about line 1105, `Action::Pin`) | After the overlay closed: `sign_newest("Pinned", by_pointer: true, click: false)`, the shutter stays the one sound. |
| P04 | mac/pin.rs `arrived` (about line 562) | After a picture from another computer is pinned: pulse it (`sign_newest("Pinned", false, false)`), before the "Pinned from …" note. Not for a duplicate. |
| P07 | mac/pin.rs Save (about line 677) | On a successful write: pulse the pin and `chip_by_pointer("Saved")` when `may_show`; the saved-file note stays as it is. |
| H14 | mac/pin.rs `sign` / `sign_frame` (about line 217) | End the pin's sign at `signal::PULSE_S`, not `busy` (CHIP_S); with less motion do not start it. |

## Windows leaving (W01-W06, W12)

Windows: `win/fade.rs` `fade_out`. When the user closes a window it shows its last picture
fading from its present opacity to nothing over `OUT_S` = 110 ms (`alpha = from * (1 -
ease_out(t / 0.11))`), takes no clicks (`WS_EX_TRANSPARENT`) and never the keyboard, and is then
destroyed. At once with less motion, when hidden, or at opacity 0. Every window still going is
taken away before any screen picture (`capture_rect`), so it is never in a screenshot nor in the
glass of the window that opens next. Nothing waits for it: focus, Cmd+V and captures go on at
once.

On the Mac the same with `NSWindow` alpha (`ignoresMouseEvents = true` at once, orderOut and
release at the end), and `signal::hush` (or the capture code) ending every such window before a
capture:

| Id | Where |
|---|---|
| W01 | mac/flyout.rs close (about line 96): only when dismissed (Esc, a click beside it); a row's command closes it at once, as a capture must neither wait for it nor find it |
| W02 | mac/history.rs `close` (about line 322) |
| W03 | mac/settings.rs close (about line 235), and the preview (mac/setside.rs) with it when it stands out whole; half out it goes at once |
| W04 | mac/welcome.rs close (about line 320) |
| W05 | mac/devices.rs close (about line 102); at once when it shows a pairing code |
| W06 | mac/update.rs close (about line 335) |
| W12 | mac/print.rs close (about line 223), mac/trim.rs close (about line 406) |

## Other windows

| Id | Where | What to do |
|---|---|---|
| W07 | mac/setup.rs (about line 95 and 196) | Setup appears with `Surface::appear` (160 ms, rising 8 points), as Update; Windows' Setup does now. |
| W10 | mac/print.rs (about line 177 and 254) | Two writers move the print window in: `View::arrived` (180 ms, 10 units) and `Surface::appear` (160 ms, 8). Show it with `Surface::show` and let `View::arrived` alone move it, as on Windows. Try the return from the printer dialogs. |
| D05 | mac/devices.rs, the two sharing switches' clicks | The knobs now travel in the shared drawing (`ui::devices::animating()` is true while they do). After such a click ask for frames while `animating()`, as Windows does (`Win::frames`). |
| D10 | mac/devices.rs (about line 89 and 484) | While Joining, work out `view.phase` on the frame timer (15 ms), not on the half-second look; stop when the page changes. Not with less motion. |
| D11 | mac/setup.rs (about line 357), mac/update.rs (about line 605) | The bar stands still with less motion now (shared); do not start the frame timer of the working page then. |
| D12 | mac/setup.rs (about line 357), mac/update.rs (about line 605) | Take the phase's start (`anim::now`) when the working page begins (each retry too), not when the window opened. |
| R01 | mac/rec.rs (about line 741 and 754) | Use `recpill::button_at_xy(x, y, scale)` with y counted from the top of the control's window (AppKit counts from the bottom: `y = height - y`), so that a click in the shadow above or below Pause/Stop is nothing. |
| N01 | mac/toast.rs (about line 146) | Windows keeps a note with Trim whole while the pointer is anywhere on the note (moving or not), with `ui::note::held_at(e, on)`. The Mac refreshes only while the button is hot: use the same rule (pointer on the note). |

## Not done anywhere yet (left for a later pass)

H06 (a reordered pinned entry glides), H08 (an arriving entry eases in), H10, H11, P06, P08, C03,
C04, C05 and R04 (capture fallbacks: a separate verification), D01-D04, D06-D09, D13, O02-O09,
R03, R05, R06, V13, V15, W11, W13-W16.

## Second pass

The rest of the audit, done on Windows and in the shared code (15 Dec 2026). Shared code that
needs no Mac copy, only a look: the overlay's menus, marks and hover times (O03-O07), the
countdown tests (O08, O09), the fading highlight left behind in Settings and the welcome
(D01, D02), the history's glides (H06, H10, H11), the whole page's warning and words (R06,
V15 drawing), the shared close glyph (V13). New shared helpers: `anim::{ARRIVE_S, RISE,
LEAVE_S, HOVER_IN, HOVER_OUT, SWAP_S, Leave, Press, lit}`, `ui::lit::{Hot, Lit}` (also as
`ui::panel::Hot`), `ui::pin::Lit`, `draw::close_ink`. Nothing to do for C05 and R04: the Mac
always keeps the card and the recording control out of captures.

| Id | Where | What to do |
|---|---|---|
| O02 | mac/overlay.rs `Action::CopyColor` (about line 1043) | Take the pointer's place as `copy_picked` does; after `close()`, `signal::chip_at(&hex, x, y)` (the quiet click with it, as Windows) instead of the note "Copied the colour". The error note stays. |
| D03 | mac/settings.rs render (about line 79) | Replace the `dt * 16` height chase with `moving \|= ui::settings::glide_height(&mut self.view, self.s)` (on the clock, 200 ms, turns round where it is, at once with less motion). |
| D04, W11 | mac/settings.rs (about line 76-90), mac/welcome.rs (about line 195), mac/print.rs (about line 180) | Tab slide and window rise 8 units (`anim::RISE`), not 10; the arrival over `anim::ARRIVE_S`. Draw these with `anim::ease_out`, not AppKit's easeOut. |
| D06, D13 | mac/setup.rs, mac/update.rs | Ask for frames while `ui::setup::animating()` / `ui::update::animating()` (the switch slides, the installed check pops, a failure's words fade in); call `ui::setup::closed()` / `ui::update::closed()` when the window opens and closes. |
| W15 | mac/print.rs, mac/trim.rs | Mouse down on an enabled button: `view.lit.press(Some(item))`; mouse up or exit: `view.lit.release()` (act on mouse up as now). Trim: set `view.animate = true` and ask for frames while `view.animating()`; Print already asks while `View::animating`. |
| H08 | mac/history.rs `reload` (about line 158) | Replace the lines that keep the chosen entry and call `follow` with `crate::ui::history::take_entries(&mut self.view, self.found.shown())` (keeps the chosen entry and, in a scrolled list, the top one where it is; a new entry rises in). |
| W13, W14 | mac/flyout.rs | `ui::panel::press(item_at)` on mouse down; `ui::panel::release()` on mouse up (before acting) and on mouse exit. The fades already run through `ui::panel::animating()`. |
| D07, D08, D09, W13, W14 | mac/devices.rs | `ui::devices::press` on mouse down, `release` on mouse up and exit. After every render ask for frames while `ui::devices::animating()`, page changes from go, joined and tick included. Work out `hover` again from the stored pointer place on each draw (a row may glide under a still pointer). Always draw into the same `surface.buf`: the new page fades in over its last contents. |
| W16, W13 | mac/pick.rs | `ui::pick::opened()` when it shows, `closed()` when it goes; frames while `ui::pick::animating()`; `press` on mouse down, `release` on mouse up and exit; clear `hover` when the pointer leaves (Enter then does nothing until an arrow key picks a row, as Windows). |
| P06 | mac/pin.rs | Keep a `ui::pin::Lit<Item>` per pin: `step(over, hover)` before each drawing, draw with `draw_lit`, frames while `busy()`; `lit.press.down(item)` on mouse down, `lit.press.release()` on mouse up or exit. Optional: redraw only `tools_rects` from kept parts, as win/pin.rs `tools_frame`. |
| P08 | mac/pin.rs close | An explicit close (X, double click, middle button) fades the window's alpha from where it is to 0 over 110 ms (`anim::LEAVE_S`, `ignoresMouseEvents` at once), then orders it out. At once before a capture (hush), for Mark up and with less motion. |
| C04 | mac/thumb.rs | The same `ui::pin::Lit` with `ui::thumb::draw_lit`; redraw while `busy()`; press down and release as above (a swipe, a drag or the card going releases it). The pulse stays for success only. |
| C03 | mac/thumb.rs, its X | Fades from its present alpha over 110 ms, taking no clicks; at once when replaced, before a capture and with less motion. |
| R03 | mac/rec.rs (about line 834) | Draw with `recpill::render_with` and a `Look`: `swap` going 0 to 1 over `recpill::GLYPH_S` (renamed from `SWAP_S`) after Pause/Resume (state and clock still at once), `lit` from a hover easing 90 ms in and 120 ms out and an `anim::Press` (held: firmer until let go; act on mouse up only over the button that went down). Frames while any of these moves. |
| R05 | mac/byhand.rs (about line 509) | Once the page is put together, fade the control's window with `hand::leave(t, anim::reduced())` (160 ms, only its strength), ending it before any capture; at once after Esc and with less motion. |
| R06 | mac/byhand.rs | Ease Done's hover 90 ms in, 120 ms out and pass it to `hand::render_with(…, says, hot)`. The warning sign and the words kept 8 units clear of Done are shared. |

Done on the Mac (16 Dec 2026): every id of the second pass above, and from the independent review: `capture_points_behind` ends fading windows, fade.rs on `anim::LEAVE_S`, Settings and the welcome on the shared constants, a history closed in its hold says "Copied", Pick's Cancel fades (W09). See FEATURES.
