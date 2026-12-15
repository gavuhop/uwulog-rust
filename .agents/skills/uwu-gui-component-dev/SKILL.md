---
name: uwu-gui-component-dev
description: >-
  Build or modify Desktop GUI views, components, theme tokens, SVG vector icons, and Zed-style
  4-layer keybindings in uwu-ui-gpui, uwu-ui-core, uwu-core-keymap, and uwu-icons. Activate when
  editing crates/ui_gpui, crates/ui_core, crates/core_keymap, crates/icons, or assets/icons.
---

# 🎨 `uwu-gui-component-dev` — `GPUI`, Theme, Icons & Keymap Runbook

---

## 1. Unidirectional GUI State Loop (`crates/ui_gpui` + `crates/ui_core`)

Inspect `crates/ui_gpui/src/workspace/mod.rs` and `actions.rs` via `./.agents/scripts/harness.sh ast-skeleton` before editing.

1. **Views & Components (`crates/ui_gpui/src/views/`, `src/components/`)**: Emit `AppAction` (`crates/ui_core/src/actions/mod.rs`) via callbacks/events; never run blocking I/O or spawn heavy scans directly inside rendering code.
2. **Dispatch (`crates/ui_gpui/src/workspace/actions.rs`)**: `GpuiShellRoot::dispatch_action` handles synchronous UI mutations (`OverlayManager`, `WorkspaceManager`) and spawns async search/pagination/source work on `self.rt` (`tokio::runtime::Handle`), passing `self.event_tx.clone()`.
3. **Async Reducer (`crates/ui_core/src/reducer.rs`)**: Background workers emit `AppEvent` (`SearchResultsReady`, `IncrementalLogsReady`, `IncrementalUnfilteredReady`, `ReversePaginationReady`); `reducer::reduce` applies them to `GuiSession` in $O(1)$ on the UI thread.
4. **60 FPS Budget (`< 16.6ms`/frame)**: Keep frozen view (`is_auto_scroll == false`) at 0% scan CPU; keep table scrolling virtualized (`views/table/`).

---

## 2. Theme Tokens (`crates/ui_gpui/src/theme.rs` & `crates/ui_core/src/theme/`)

- Always pull colors from the active `GpuiTheme` structs (`surfaces`, `borders`, `text`, `selection`, `status`, `log_table`, `controls`, `ansi`).
- Do NOT hardcode `gpui::rgb(...)` / `gpui::rgba(...)` inside `views/` or `components/` (exception: OS-native window buttons in `views/header/window_controls/`).

---

## 3. Adding Vector SVG Icons (`assets/icons/` + `crates/icons`)

1. Place the clean `.svg` asset at `assets/icons/<snake_name>.svg`.
2. Register the variant in `IconName`, `IconName::file_stem()`, `IconName::path()`, and `IconName::ALL` inside [crates/icons/src/lib.rs](../../../crates/icons/src/lib.rs).
3. Update `test_icon_count` in `crates/icons/src/lib.rs` (which asserts `IconName::ALL.len()`, existence of every SVG, and no dangling unmapped SVGs in `assets/icons/`).
4. Verify:
   ```bash
   ./.agents/scripts/harness.sh test-tier 0    # Tests uwu-icons --all-features
   ```

---

## 4. Adding Shortcuts (`crates/core_keymap`)

1. Add the variant to `define_actions! { ... }` (`canonical_name`, aliases) and `KeyAction::all()`, `category()`, `display_name()`, `description()` in [crates/core_keymap/src/action.rs](../../../crates/core_keymap/src/action.rs).
2. Register default keybindings in `KeymapManager::register_defaults()` ([crates/core_keymap/src/manager.rs](../../../crates/core_keymap/src/manager.rs)) with the appropriate `KeyContext` (`Global`, `Table`, `SearchInput`, `Autocomplete`, `Modal`, `RemoteServers`).
3. Map `KeyAction` $\rightarrow$ `AppAction` inside `crates/ui_gui/src/keymap/mod.rs` (`KeyActionExt`) and ensure `UwuGuiApp::resolve_active_key_context` (`app/mod.rs`) picks the right stack context.
4. Avoid binding conflicts by checking existing bindings via `./.agents/scripts/harness.sh keymap` or `manager.rs`.

---

## 5. Headless GUI Testing (`crates/ui_gui/src/app/tests/`)

- Use `create_test_app()` in [test_helpers.rs](../../../crates/ui_gui/src/app/tests/test_helpers.rs) inside `#[tokio::test]` (no native OS window required).
- Verify all changes:
  ```bash
  ./.agents/scripts/harness.sh check-arch
  ./.agents/scripts/harness.sh test-tier 3    # core_workspace & core_keymap
  ./.agents/scripts/harness.sh test-tier 4    # uwu-ui-gui headless suite
  ```

---

## 6. Notifications, Toasts & Error Feedback

### Mandatory Decision Rule (Ask Developer First)
Before implementing any new notification, warning, or error message in `ui_gui`, **ask the developer** which display mode they want and recommend one based on context:
1. **Option A — Bottom-Right Toast** *(recommended for async, background, or global workspace notices unrelated to a specific modal/input)*
2. **Option B — Inline Error Banner** *(recommended for immediate failures tied to a specific action, form, picker, or modal, e.g. trying to enter a Dev Container without `.devcontainer` config)*

### Form A: Bottom-Right Stacked Toast
References: [collision_toast.rs](../../../crates/ui_gui/src/views/collision_toast.rs), [devcontainer.rs](../../../crates/ui_gui/src/views/header/devcontainer.rs), [toolbar.rs](../../../crates/ui_gui/src/views/header/toolbar.rs), [views/mod.rs](../../../crates/ui_gui/src/views/mod.rs).

- **Stacking Order (Bottom-Newest)**: Render at `Order::Foreground`, `Align2::RIGHT_BOTTOM`, `x = -16.0`, base `y = -16.0`. **The newest / highest-priority toast sits at the bottom (`-16.0`), pushing older visible toasts upward** (e.g. step `-68.0` / `-84.0` depending on toast height; track visible stack height or boolean visibility flags in `views/mod.rs` so toasts never overlap).
- **Frame & Tokens**:
  - `fill(theme.surfaces.mantle)`
  - `stroke(Stroke::new(1.0, accent_or_border))` (`theme.status.error`, `theme.status.warning`, or `theme.borders.border`)
  - `corner_radius(CornerRadius::same(8))`, `inner_margin(Margin::symmetric(12, 10))`
  - `Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(55) }`
- **Content Layout**: `ui.horizontal`: `15x15` `IconName` (colored with matching status token) -> `ui.vertical` (`12.0` strong `theme.text.primary` title + `11.0` `theme.text.muted` detail) -> optional action `AppButton` + `IconButton::new(IconName::Close).size(22.0)`.

### Form B: Inline Context Error Banner
References: [devcontainer_picker.rs](../../../crates/ui_gui/src/views/remote_servers/devcontainer_picker.rs#L199-L223), [ssh_picker.rs](../../../crates/ui_gui/src/views/remote_servers/ssh_picker.rs#L84-L100).

- **Placement**: Render directly inside the active modal, picker, or section where the error occurred (not as a floating toast).
- **Frame & Tokens**:
  - `fill(theme.status.error.gamma_multiply(0.15))`
  - `stroke(Stroke::new(1.0, theme.status.error))`
  - `corner_radius(CornerRadius::same(6))`, `inner_margin(Margin::symmetric(10, 8))`
- **Content Layout**: `ui.horizontal`: `14x14` `IconName::AlertTriangle` (`theme.status.error`) + `4px` gap + wrapped `egui::Label` (`RichText::new(err_msg).size(11.5).color(theme.status.error)`).

---

## 7. Zed-Style Ghost List & Pointer-Following Active Highlight (UI Design Standard)

To keep menus, popovers, and pickers visually unified with Zed (high-density desktop productivity UI, low chrome, clear focus) without drifting from `uwulog`'s log-viewer goals:

- **Pattern Name**: **Ghost List Item with Unified Pointer-Following Highlight** *(Zed `ListItem` / `ContextMenu` / `Picker` style — part of Minimalist / Low-Chrome Desktop Utility Design)*.
- **Surface & Hover Tokens**:
  - **Rest state**: Transparent (`gpui::transparent_black()`), no permanent heavy filled box or border on individual menu/picker rows or footer action rows.
  - **Active / Hover state**: Single unified highlight pill using `theme.surfaces.surface1` (`rounded(px(4.0))`). Never mix a stuck `surface0` selection background with a separate faint `log.row_hover` hover background.
- **Single Active Focus Sync (Pointer + Keyboard)**:
  - Interactive pickers (`ProjectPicker`, `MainMenu`, `SourceSwitcher`, `Autocomplete`, `RemoteServers`) MUST synchronize pointer hover with keyboard `selected_index` via `.on_hover(...)`: moving the mouse moves the active `selected_index` pill smoothly under the pointer, and pressing Up/Down arrows moves the exact same pill. At most **one** active highlight pill appears at any time.
- **Scrollable List Discipline**:
  - Never combine `.overflow_y_scroll()` directly with `.flex().flex_col()` on a `max_h(...)` container without an inner flex column wrapper — always place `.overflow_y_scroll()` on an outer block viewport wrapping an inner `div().w_full().flex().flex_col()` (plus `.flex_shrink_0()` on rows) so Taffy never squishes or overlaps rows.
- **Shared Primitives (Mandatory)**: Always build menu, picker, context-menu, and modal list rows with `ListItem`, `ListSubHeader`, `ListSeparator`, and `ScrollableList` from [list_item.rs](../../../crates/ui_gpui/src/components/ui/list_item.rs) instead of hand-rolling raw `div().hover(...)` rows. Override per-view specifics via builder methods (`.bg(...)`, `.hover_bg(...)`, `.border_color(...)`, `.rounded(...)`, `.height(...)`/`.min_height(...)`, `.start_slot(...)`, `.end_slot(...)`, `.end_hover_slot(...)`, `.tooltip_with_meta(...)`).
- **References**: [list_item.rs](../../../crates/ui_gpui/src/components/ui/list_item.rs), [menu_popup.rs](../../../crates/ui_gpui/src/components/menu_popup.rs), [project_picker.rs](../../../crates/ui_gpui/src/views/modals/project_picker.rs).
