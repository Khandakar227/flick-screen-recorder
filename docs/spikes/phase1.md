# Phase 1 spike findings (2026-11-26)

Machine: Ubuntu 24.04, GNOME 46 Wayland, eDP-1 1920×1080 @ 144 Hz, scale 1.0.

## S4 — Screenshot portal (non-interactive)

| Question | Finding |
|---|---|
| (a) Permission dialog | Yes, on the first call only. The permission is stored under an empty app ID (`''`), as for any unsandboxed app |
| (b) Flash / sound | **Both, on every call** |
| (c) Pointer in the image | Not checked here; to be checked in Task 13's manual run |
| (d) Where the file goes | `~/Pictures/Screenshot.png`, `Screenshot-1.png`, … in the Pictures **root**. GNOME never deletes them |
| (e) Latency | **About 1 s per call**, every call (consecutive files ~6.0 s apart with a 5 s sleep between calls) |
| (f) Image size | Not recorded; the files were deleted at the user's request. Task 13 checks this through `image_scale` |

## S5 — Overlay window opened from a GNOME custom shortcut

Tested with Ctrl+Alt+J while Text Editor was focused (Win+F12 is a media key on this laptop).

| Question | Finding |
|---|---|
| (a) On top, covers the top bar | Yes |
| (b) Keyboard focus without clicking | Yes. Esc worked immediately, every time |
| (c) Open animation | A short GNOME open animation is visible |
| (d) Activation env vars from the shortcut | None: `XDG_ACTIVATION_TOKEN` and `DESKTOP_STARTUP_ID` are both absent, and focus works anyway |
| (e) Latency, client start → first frame | First open 437 ms (cold GTK/GL start); after that **43–64 ms** |

Note: forwarding the client's environment (needed for `FLICK_T0`) requires `gio::ApplicationFlags::SEND_ENVIRONMENT` in addition to `HANDLES_COMMAND_LINE`.

## Decisions (superseded the same day by S5b and S7 below)

- **Screenshot flow: live overlay, grab on confirm** (the user's choice, 2026-11-26). A frozen grab at overlay open would cost ~1 s plus a flash and a click before the overlay appears.
  - Print opens a transparent overlay over the live screen.
  - On Enter, the overlay **veils**: it draws nothing but stays mapped and focused.
  - Flick then grabs through the portal, crops, and sets the clipboard while still focused.
  - Only then does the overlay close.
  - The cost: menus and tooltips that close when the overlay opens can't be captured.
- **Show Pointer:** hidden in screenshot mode. The portal has no pointer option.
- **Portal file:** Flick deletes it right after reading it.
- **Overlay technique:** confirmed. The open animation is accepted for now. The fallback is the add-on's single allowed extension (PLAN.md §6.6), in Phase 4.
- **Targets:** hotkey → overlay visible ≤ 150 ms. Enter → clipboard set and file saved ≤ 1.5 s, of which the portal accounts for about 1 s.

## S5b — Transparent fullscreen overlay (found during Task 13's hands-on check)

The live overlay showed as solid black. Experiments, each grabbed through the portal:

| Window | Behind the transparent half |
|---|---|
| Fullscreen, GL renderer | pure black `(0,0,0)` |
| Not fullscreen, 1920×1080 | the desktop shows through |
| Fullscreen, cairo renderer | pure black |
| Fullscreen, GTK opaque region cleared | pure black |

**Root cause:** GNOME 46 draws nothing behind a fullscreen window, so a see-through fullscreen overlay is impossible without code inside GNOME Shell. The same frozen-first design appears in Kooha and Flameshot for this reason. The earlier S5 test used an opaque window, so it couldn't catch this.

## S7 — One frame through the ScreenCast portal

`ashpd` ScreenCast session (monitor, cursor hidden, `persist_mode` 2), then `pipewiresrc ! videoconvert ! appsink` for one frame, then close.

| Run | Session started | First frame | Closed |
|---|---|---|---|
| First (GNOME's picker dialog) | ~37.7 s (user choosing) | +89 ms | +108 ms |
| With the restore token, 5 runs | 16–35 ms | **49–88 ms** | 55–95 ms |

- No flash, no sound, no pointer (cursor hidden). Frames are 1920×1080.
- **GNOME's orange "sharing" pill** (top bar, right side) is visible in every frame.

## Decision (user, 2026-11-26)

- **Freeze via the screen-share frame and keep the pill.** Print grabs one ScreenCast frame (~60 ms), then shows it frozen in an opaque fullscreen overlay. Full-screen shots and shots of the top bar's right side include GNOME's sharing pill.
- The veil and the second grab are gone. The clipboard is set while the frozen overlay still has focus.
