# Phase 1 execution log

Copied from the plan's execution ledger before its workspace was deleted. Every `Ruling:` is a decision made during implementation; `minor (deferred)` lines are review findings not fixed in Phase 1.

Spec: /home/shakib/Dev/flick_screen_recorder/PLAN.md
Setup: Ruling: work on branch `phase1` in place, no separate worktree — repo was created empty for this plan, so there's nothing to isolate from; cost if wrong: none (branch can be discarded).
Setup: Ruling: .gitignore also ignores /.superpowers/ (plan said /target only) — keeps the plan workspace out of commits; cost if wrong: none.
Pre-flight:
- T2→T3/T4/T9/T11/T13: Point/Rect/PxRect/Layout/Direction/fixtures — consistent.
- T3→T6/T11/T13: SavedSelection defined in selection.rs, UiState holds it — consistent.
- T6→T7/T14: SavedShortcuts — consistent.
- T4→T10/T11/T13: RgbaImage, decode_png, crop, encode_png_fast — consistent.
- T8→T13: Event::SaveFinished(Result<Option<PathBuf>,String>) matches capture::store callback — consistent.
- T10→T13: Grab{png,image} feeds Frozen{image,png,texture,scale,bounds}; controller GrabFinished carries only Ok(()) — AppState holds the Grab. Consistent.
- T11/T12→T13: CaptureTarget, UiCommand, Overlay API — consistent.
Task 0: Ruling: command-line handler returns i32 (plan said glib::ExitCode) — gio 0.20's connect_command_line requires i32; cost if wrong: none.
Task 0: complete (commits 92d3eb5..c83014d, tests: cargo test → test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s)
Task 1: Ruling: screenshot flow changed from frozen-at-open to live overlay + grab on confirm — S4 showed ~1 s, flash and shutter per portal grab; user chose this option explicitly (2026-11-26); PLAN.md §3/§5.3/§6.5/§7/§9 and plan Tasks 8/11/13/15 updated; cost if wrong: open menus/tooltips can't be captured.
Task 1: Ruling: overlay "veils" (transparent, still focused) during the grab instead of closing — GNOME only accepts a clipboard set from a focused client; cost if wrong: if a transparent window shows in the grab, Task 13 check 8 catches it.
Task 1: Ruling: app flags must include SEND_ENVIRONMENT (Task 13) — S5 showed cmd.getenv is empty without it; cost if wrong: none.
Task 1: Ruling: S5 test shortcut moved from Super+F12 to Ctrl+Alt+J — F12 is a media key on this laptop; cost if wrong: none (throwaway).
Task 1: note: S4(c) pointer-in-image and S4(f) image size not recorded (files deleted on request) — deferred to Task 13 check 9.
Task 1: complete (commits c83014d..84539ce, tests: cargo test → test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s)
Task 2: complete (commits 84539ce..31aa9ca, tests: cargo test geometry → test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s)
Task 3: Ruling: resize moves the grabbed corner by the pointer's delta (not to the pointer's absolute position) — avoids a jump of up to 16 px when grabbing near a handle; tests unchanged; cost if wrong: none.
Task 3: complete (commits 31aa9ca..a707e93, tests: cargo test selection → test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 11 filtered out; finished in 0.00s)
Task 4: complete (commits a707e93..022abaa, tests: sh -c 'cargo test image:: && cargo test --release -- --ignored encode_1080p_under_100ms' → test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 29 filtered out; finished in 0.05s)
Task 5: complete (commits 022abaa..1f9a3aa, tests: cargo test output → test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 30 filtered out; finished in 0.01s)
Task 6: complete (commits 1f9a3aa..c698161, tests: cargo test config → test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 35 filtered out; finished in 0.00s)
Task 7: Ruling: restore() falls back to the spec's own binding when no original was saved (plan said ["Print"]) — identical for SCREENSHOT, and correct for Phase 2's RECORD; cost if wrong: none.
Task 7: Ruling: install clears GNOME's binding before setting Flick's custom binding and writes the custom-keybindings list last; restore does the reverse — gsd-media-keys can't grab a key GNOME Shell still holds; cost if wrong: Print might need a re-login to start working (checked in Task 14).
Task 7: complete (commits c698161..afecabe, tests: cargo test shortcuts → test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 39 filtered out; finished in 0.00s)
Task 8: complete (commits afecabe..8117e1d, tests: cargo test controller → test result: ok. 9 passed; 0 failed; 0 ignored; 0 measured; 45 filtered out; finished in 0.00s)
Task 9: complete (commits 8117e1d..38d1db3, tests: cargo test keys → test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 54 filtered out; finished in 0.00s)
Task 10: complete (commits 38d1db3..0df8a9f, tests: cargo test portal → test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 61 filtered out; finished in 0.01s)
Task 11: Ruling: Tasks 11 and 12 committed together, and their manual checks are merged into one hands-on session with Task 13's — the user does every visual check in one sitting instead of three; cost if wrong: a panel/overlay bug is found one task later. Automated smoke test run instead at this point: overlay shows, veils in 17 ms, closes cleanly, no GTK criticals.
Task 11: Ruling: Overlay gained panel_window(), plus crate-internal add_decoration/set_on_source_changed/state (not in plan's interface) — needed for Task 12's panel and Task 13's timing hook; cost if wrong: none.
Task 13: Ruling: hands-on check found the overlay black and the selection border in the grab. Root cause (spike S5b): GNOME 46 draws nothing behind a fullscreen window, so a live see-through overlay is impossible. User chose (2026-11-26) a frozen overlay from one ScreenCast frame (spike S7: 49–88 ms) and accepted GNOME's sharing pill in the frame. Plan "Revision" section records the changes to Tasks 8/10/11/13; spec §3/§5.3/§6.5/§7/§9 updated. Cost if wrong: full-screen shots carry the orange pill (user accepted).
Task 13: Ruling: capture sound added (theme "screen-capture" via GStreamer playbin, honours org.gnome.desktop.sound event-sounds) — user noticed no sound after the switch away from GNOME's Screenshot portal; GNOME's own tool plays it; cost if wrong: none (setting respected).
Task 13: Ruling: the frozen frame covers only the streamed monitor (single-source ScreenCast); overlay windows are matched to GDK monitors by connector — Phase 1 targets a single-monitor laptop; multi-monitor capture deferred to Phase 5; cost if wrong: on multi-monitor setups only the remembered monitor can be captured.
Task 13: Ruling: GStreamer is initialised at startup (global constraint said none in Phase 1) — needed for the ScreenCast grab, and keeps the first Print fast; idle cost checked in Task 15.
Task 13: note: for the hands-on check, Flick's state was seeded with the spike's ScreenCast restore token (same host app id) so the user didn't see GNOME's picker twice.
Task 13: hands-on check (user, 2026-11-26): all 11 checks + failure case pass after the rework; "overlay opens fast now".
Task 11: complete (commits 0df8a9f..9ca4739, tests: cargo test → test result: ok. 68 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s)
Task 12: complete (commits 0df8a9f..9ca4739, tests: cargo test → test result: ok. 68 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s)
Task 13: complete (commits f047862..9ca4739, tests: cargo test → test result: ok. 68 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s)
Task 14: Ruling: the welcome text adds "The first time, GNOME asks which screen Flick may capture." — the ScreenCast picker appears on the first Print; cost if wrong: none.
Task 14: Ruling: install errors use a new notify_problem(title, body) with title "Couldn't set up Print" (plan reused "Screenshot failed") — accurate title; cost if wrong: none.
Task 14: Ruling: config is re-read on every command-line request — edits or a deleted config take effect without restarting Flick; cost if wrong: a tiny file read per Print.
Task 14: Ruling: gio added as a direct dependency with feature v2_80 — for ApplicationCommandLine::print_literal (GLib 2.80 on target); cost if wrong: none.
Task 14: hands-on check (user, 2026-11-26): steps 1–5 (take over, restore, re-take, uninstall self-heal, put back) all pass; capture sound plays.
Task 14: complete (commits 9ca4739..b2d2e5e, tests: cargo test → test result: ok. 68 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s)
Task 15: Ruling: removed code left unused by the grab switch (decode_png → test-only helper, ImageError::Decode, Layout::monitor_at, SelectionModel::bounds, Overlay::current_target; decode_rgb test dropped) — required for clippy -D warnings; cost if wrong: Phase 5 re-adds monitor_at for multi-monitor.
Task 15: Ruling: two targets missed and recorded, not weakened — cold first overlay 277 ms (≤200), idle memory after use ~112 MB (≤60; 45 MB before first use). Capture→saved not measured end-to-end after the grab switch. All raised to the user in the final message.
Task 15: complete (commits b2d2e5e..8fab285, tests: sh -c 'cargo clippy --all-targets -- -D warnings && cargo test' → test result: ok. 67 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s)
Final review: fresh reviewer subagent (opus). Verdict "ready to merge: with fixes"; 0 critical, 4 important, 11 minor.
Final: Ruling: re-graded reviewer Minor 8 (overlay lingers after Super/Alt+Tab, Print then ignored) to Important — a normal user leaving the overlay sees Print stop working; GNOME's UI can't get into that state; cost if wrong: focus-loss cancel could fire on an unexpected focus change.
Final: fixed Alt+F4 leaves dead black window — outside_close_cancels_and_lets_window_close, our_own_close_proceeds_without_cancel RED(missing fn)→GREEN, suite 75/75
Final: fixed Enter ignored after clicking a panel button — overlay_keys_run_before_focused_buttons RED→GREEN, suite 75/75
Final: fixed overlay lingers after focus loss — focus_moving_to_another_app_cancels, focus_loss_before_first_focus_or_while_closing_does_not_cancel RED→GREEN, suite 75/75
Final: fixed deleted/corrupt config breaks takeover/restore — reinstall_after_lost_config_records_no_empty_original, restore_without_original_resets_gnome_default (both shown failing on the old logic), is_installed_reads_live_settings RED→GREEN, suite 75/75; app: --restore-shortcuts and "Not Now" use live GSettings
Final: Ruling: reviewer Important 4 (Phase 1 "done when" §7 targets missed: cold overlay 277 ms, idle memory after use ~112 MB, capture→saved unmeasured) — not a code fix; raised to the user to accept or fix; cost if wrong: Phase 1 declared done with two perf misses.
Final: minor (deferred): '%' in the install path is expanded by gsd-media-keys and self-heals Print back to GNOME (refuse or double '%')
Final: minor (deferred): current_exe() may be empty or "… (deleted)" after dev-install replaces the binary; refuse to install unless exe.is_file()
Final: minor (deferred): a grab that fails after Start loses GNOME's single-use restore token; next Print shows the picker again
Final: minor (deferred): NaN/inf/≤0 sizes in a hand-edited state.toml give an invisible 1-px selection; reject in restore()
Final: minor (deferred): a 0×0 frame passes image_scale (NaN) and would panic in MemoryTexture::new; guard it
Final: minor (deferred): a failed write_all leaves a partial "Screenshot from …png" behind; remove it on error
Final: minor (deferred): shutter sound ignores GNOME's System Sounds volume (no media.role=event on playbin)
Final: minor (deferred): `flick --restore-shortcuts` starts a background Flick that stays running
Final: minor (deferred): PLAN.md still has pre-switch text (lines ~340–341, state machine without Grabbing, picker "on first recording") — fix with the Phase 2 spec update
Final: minor (deferred): dev-install.sh writes Exec= unquoted; a $HOME with a space breaks the desktop/autostart files
