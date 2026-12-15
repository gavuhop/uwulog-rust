# Independent Auditor Holdout Scenarios (`migration_oracle/holdout_scenarios.md`)

> **Strictly for Independent Auditor / Critic verification.**
> Coder agents MUST NOT hardcode special cases for these scenarios. When a holdout scenario fails, the Auditor reports **only the observable behavioral/visual symptom** back to the Coder.

---

## Stage 1 — Shell, Theme, Primitives, Window Controls & Toasts
- **H1.1 Rapid Theme Switching**: Switch sequentially through all 5 presets (`nord_dimmed -> light -> tokyo_night -> catppuccin_mocha -> one_dark`) and verify zero stale surfaces, readable text contrast on every control, and no panic or stuck repaint.
- **H1.2 Toast Stacking Cap & Ordering**: Push 6 toasts rapidly with mixed tones (`Info`, `Success`, `Warning`, `Error`). Verify anchor stays bottom-right (`(-16, -16)`), newest toast sits at the bottom pushing older visible toasts upward, and dismiss buttons remove the exact clicked toast without index drift.
- **H1.3 Min Window Geometry (`800x500`)**: Resize window down to `800x500`. Verify zero clipped header buttons, no overlapping window controls, and Welcome view remains scrollable/usable.

## Stage 2 — Header, Pure GPUI TextInput (IME + DSL Highlight), Autocomplete & History
- **H2.1 Vietnamese & UTF-8 Multi-byte Cursor Safety**: Type accented Vietnamese strings (`"lỗi kết nối cơ sở dữ liệu"`), move cursor left/right, `Backspace`, `Ctrl+A`, copy/paste, and delete mid-word. Verify zero UTF-8 char-boundary panic and correct cursor pixel position.
- **H2.2 Complex Filter DSL Highlighting**: Enter `level:error AND (service:"auth-api" OR latency >= 250) NOT message~"timeout"`. Verify syntax token spans align 1:1 with character offsets and do not shift during horizontal text scroll.
- **H2.3 Autocomplete Keyboard Priority**: With `autocomplete_popup` open, press `ArrowDown`, `ArrowUp`, `Enter`, and `Escape`. Verify `Table` navigation does NOT fire underneath and `Escape` closes only the autocomplete popup without closing the workspace or other overlays.

## Stage 3 — Virtualized Log Table (`uniform_list`)
- **H3.1 100k-Row + 10KB ANSI Line Stress**: Load 100,000 synthetic logs including rows with 10KB ANSI-colored JSON payloads. Verify frame render stays `< 16.6ms`, memory does not explode from unvirtualized DOM nodes, and ANSI stripping/coloring matches `egui`.
- **H3.2 Unlatch / Relatch Integrity**: While streaming live logs, scroll up 20 rows -> verify `autoscroll` unlatches and frozen viewport does NOT jump on incoming batches. Scroll back to bottom (or press latch toggle) -> verify smooth resume to tail.
- **H3.3 Reverse Pagination Boundary**: Scroll to top of a filtered and an unfiltered stream -> verify `LoadOlderLogs` triggers once without duplicate IDs, preserves relative visual anchor row (no violent jump), and stops cleanly at `reached_oldest = true`.
- **H3.4 Column Resize + Drag-Reorder + Session Isolation**: Resize `message` column and drag `level` before `timestamp` in Session A, switch to Session B, then switch back to Session A. Verify column layout and scroll offsets stay isolated per `session.id`.

## Stage 4 — Detail Inspector, Project Picker & Container/Source Switcher
- **H4.1 Clustered Fields & Copy/Filter Actions**: Open a log event with nested JSON fields, explicit nulls (`n:` markers), and ANSI text. Verify clicking field context menu (`Include`, `Exclude`, `Copy Value`) dispatches exact `AppAction` and updates search bar.
- **H4.2 Overlay LIFO Stack**: Open `MainMenu -> ThemeSubmenu`, then press `Escape` once -> only `ThemeSubmenu` closes; press `Escape` again -> `MainMenu` closes. Open `ProjectPicker` while `Detail` is open -> `Escape` closes `ProjectPicker` without losing selected log.

## Stage 5 — Modals & Full Keymap Parity
- **H5.1 Chord Conflict & Key Customizer Capture**: Open `KeymapModal -> KeyCustomizerPopup`, record a multi-modifier keystroke (`Ctrl+Shift+K`) and a conflicting keybinding. Verify conflict detection warns cleanly, saving applies immediately to `KeymapManager`, and `Escape` cancels capture without dismissing the parent `KeymapModal`.
- **H5.2 Modal Focus Trap**: While `LaunchModal` or `ColumnsModal` is open, pressing table shortcuts (`j`/`k`, `Space`, `/`) must NOT leak through to the background table or search bar.

## Stage 6 — Remote Servers Ecosystem
- **H6.1 SSH Interactive AskPass & Mid-Stream Disconnect**: Trigger interactive password/host-key prompt in `ssh_picker`, submit invalid input -> verify **Inline Error Banner** renders inside the modal (not hidden behind it and not swapped to a toast), cancel cleanly without leaking child process, and retry succeeds.
- **H6.2 DevContainer Probe & Switcher Isolation**: Open `devcontainer_picker` when Docker daemon is unavailable -> verify non-blocking UI (`< 16.6ms`), clear inline error banner, and other local tabs remain fully responsive.

## Stage 7 — Cutover, Benchmarks & Cross-Platform
- **H7.1 Idle Resource Check**: Leave app open with 50k loaded logs idle for 30 seconds -> verify near-zero idle CPU usage (no runaway `cx.notify()` repaint loop).
- **H7.2 Clean Shutdown**: Close window during active log streaming and active remote connection -> verify Tokio runtime and child processes terminate cleanly with zero hang.
