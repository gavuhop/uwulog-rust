# Sổ tay & Lộ trình Migrate sang Thuần `gpui` (`GPUI_MIGRATION_GUIDE.md`)

> **Mục tiêu**: Di chuyển tầng trình diễn Desktop GUI của `uwulog-rust` từ `egui`/`eframe` (`crates/ui_gui`) sang **thuần `gpui`** (Zed GPU UI framework, **không dùng** thư viện widget ngoài như `gpui-component`) theo mô hình **Strangler Pattern + Tam quyền phân lập + Khóa chống AI bịp**, bảo toàn 100% kiến trúc 5-Tier 1-Way DAG.

---

## 1. Kiến trúc Đích & Ranh giới 5-Tier DAG

Toàn bộ Tiers 0, 1, 2 và `uwu-core-workspace` (Tier 3) **giữ nguyên 100%**, không phụ thuộc UI framework:

| Tier | Crate | Trạng thái khi Migrate |
| :--- | :--- | :--- |
| **Tier 0** | `core_util`, `core_schema`, `core_protocol`, `core_filter` | Giữ nguyên 100% |
| **Tier 0** | `uwu-icons` | Thêm feature `gpui` song song với `egui` (giữ nguyên `36` SVG trong `assets/icons/`) |
| **Tier 1** | `driver_transport`, `driver_sources` | Giữ nguyên 100% |
| **Tier 2** | `core_engine` (Arrow + Rayon) | Giữ nguyên 100% |
| **Tier 3** | `core_workspace` | Giữ nguyên 100% |
| **Tier 3** | `core_keymap` | Thêm feature `gpui` song song với `egui` (`to_gpui` / `from_gpui` / context dispatch) |
| **Tier 3/4** | `uwu-ui-core` *(tạo ở Stage 0)* | Tách phần UI-agnostic từ `ui_gui`: `state/`, `actions/`, `session.rs`, `reducer.rs`, `overlay.rs`, `theme/{schema,presets,registry,tokens}` |
| **Tier 4** | `uwu-ui-gui` (`egui`) | **Đóng băng làm Golden Differential Oracle** cho tới hết Stage 7 |
| **Tier 4** | `uwu-ui-gpui` *(thuần `gpui`)* | Ứng dụng GPUI mới xây dựng song song qua Stages 0 → 7 |
| **Tier 4** | `uwu-ui-conformance` *(test độc lập)* | Bộ test Logic Differential + UX `#[gpui::test]` + Geometry Bounds (nằm trong vùng bị khóa Seal Lock) |

### Quy ước Kỹ thuật Thuần `gpui` (Pure GPUI)
- **Không kéo thư viện widget ngoài**: Tự xây dựng bộ primitives tối giản, kiểm soát hoàn toàn focus/IME/hiệu năng trong `crates/ui_gpui/src/components/ui/`: `Button`, `IconButton`, `TabButton`, `Badge`, `Modal`, `Popover`, `ContextMenu`, `Toast`, `ScrollBar`, và `TextInput` (hỗ trợ IME tiếng Việt/UTF-8, cursor, selection, clipboard, syntax highlight Filter DSL).
- **Bảng log ảo hóa (`LogTable`)**: Xây trên `gpui::uniform_list` với fixed row height, đồng bộ cuộn ngang/dọc theo `session.id`, autoscroll latch/unlatch, reverse pagination, resize & drag-reorder cột.
- **Unidirectional Loop & Tokio Bridge**: Mọi hành động UI đi qua `AppAction` → dispatcher → Tokio/Rayon background task → `AppEvent` → `reducer::reduce` → `cx.notify()`. Tuyệt đối không blocking I/O trên GPUI main thread, không `.unwrap()`/`.expect()` runtime ngoài `#[cfg(test)]`.
- **Theme Tokens**: Mọi màu sắc trong `views/` và `components/` phải đọc từ `theme::tokens` (chuyển sang `gpui::Hsla`); cấm hardcode `gpui::rgb(...)` / `gpui::hsla(...)` ngoài `theme/` và `window_controls/`.

---

## 2. Nguồn Chân Lý Tiến Độ & Tam Quyền Phân Lập

Mọi phiên AI bắt đầu làm việc trên nhánh migrate **BẮT BUỘC** đọc trạng thái hiện tại bằng:

```bash
./.agents/scripts/harness.sh migration-status
```

### Kho Oracle Độc Lập (`migration_oracle/`)
- **`migration_oracle/progress.json`**: Trạng thái 8 Stages (`not_started` → `oracle_ready` → `red_verified` → `in_progress` → `audited` → `done`), số lượng test thực chạy tối thiểu (`min_executed_tests`), và cờ khóa chống bịp (`seal`).
- **`migration_oracle/parity_manifest.json`**: Danh sách đầy đủ `213` mục đối chiếu trích xuất tự động từ bản `egui` gốc (`AppAction`, `AppEvent`, `OverlayLayer`, `KeyAction`, `KeyContext`, `Theme` presets, `36` SVG icons, và toàn bộ `views`/`components`).
- **`migration_oracle/holdout_scenarios.md`**: Kịch bản biên giấu kín dành riêng cho **Independent Auditor Agent**.

### Tam Quyền Phân Lập (Chống AI Tự Chấm Điểm)
1. **Oracle / Test Author** *(chạy khi unsealed, đầu mỗi Stage)*: Viết Spec, cập nhật `crates/ui_conformance/` tests (Logic + UX `#[gpui::test]` + Geometry), chụp Golden Screenshots từ `egui`, chạy **Red Check** (`verify-migration <N> --red-check` phải **FAIL**).
2. **Migrator / Coder AI** *(chạy khi **SEALED**)*: Chỉ được sửa `crates/ui_gpui/`, `crates/ui_core/`, và adapter `core_keymap`/`icons`. Bị Hook chặn tuyệt đối không thể sửa test, oracle, `ui_gui`, hay scripts.
3. **Independent Auditor / Critic AI** *(context sạch, read-only)*: Soi `git diff`, chạy kiểm chứng độc lập, đối chiếu `holdout_scenarios.md` và ảnh `golden` vs `actual`. Trả `APPROVE` hoặc `REJECT`.

---

## 3. Bộ 7 Khóa Chống AI Bịp

1. **Repo-State Seal Lock (`pre_write_guard.py` + `pre_command_guard.py`)**: Khi `migration_oracle/progress.json` có `seal.sealed == true`, Hook chặn cả `write_file`, `edit_file`, lẫn lệnh shell ghi đè (`>`, `sed -i`, `rm`, `mv`, `git checkout`, `python -c`) nhắm vào `migration_oracle/`, `crates/ui_conformance/`, `crates/ui_gui/`, `.agents/scripts/`, `.agents/hooks.json`, và chặn AI chạy `unseal`.
2. **AST Anti-Cheat Scanner (`verify_migration.py scan-anticheat`)**: Fail cứng với `todo!()`, `unimplemented!()`, `unreachable!()` ngoài test, wildcard `_ => {}` nuốt nhánh `AppAction`/`AppEvent`/`OverlayLayer`/`KeyAction`, `#[ignore]`, màu raw trong `views/`/`components/`, hàm test rỗng không có assertion, và hardcode fixture test trong code production.
3. **Red → Green Gate (`--red-check`)**: Chứng minh bộ test mới thực sự FAIL trước khi Coder viết code.
4. **Executed Test Count Floor**: `verify-stage --run-tests` parse kết quả `cargo test` và ép `failed == 0`, `ignored == 0`, `passed >= min_executed_tests`.
5. **Hidden Holdout Scenarios**: Chỉ Auditor sử dụng để chống Coder overfit vào public test.
6. **External Execution Proof (0-Token Subprocess)**: Workflow `gpui_migration_stage.py` tự chạy `subprocess.run` kiểm chứng độc lập, không tin lời khai "đã pass" của Coder.
7. **5 Circuit Breakers trong Workflow**:
   - *Pre-flight Fail-Fast* (`0` token nếu chưa bật Seal Lock hoặc sai Stage).
   - *Hard Round Cap* (`max_rounds = 3`, trần cứng `5`).
   - *Stagnation / Identical-Error Breaker* (ngắt sớm ngay khi 2 vòng liên tiếp cùng `error_signature` hoặc số lỗi không giảm).
   - *Zero-Diff / Blocked Breaker* (ngắt ngay khi Coder không sửa file nào hoặc báo bị block).
   - *Auditor Repeat-Rejection Breaker* (ngắt & leo thang lên developer khi Auditor reject cùng lỗi).

---

## 4. Lộ trình 8 Giai đoạn (Stage 0 → Stage 7)

| Stage | Trọng tâm (Thuần `gpui`) | Exit Gate bắt buộc |
| :--- | :--- | :--- |
| **Stage 0** | Tách `crates/ui_core`, thêm feature `gpui` cho `core_keymap` & `icons`, dựng skeleton `crates/ui_gpui` + `crates/ui_conformance`, chụp Golden Screenshots từ `egui` | `egui` vẫn pass 100% `harness.sh verify`; `ui_gpui` build & khởi chạy được cửa sổ trống; `0` drift trên `parity_manifest.json` |
| **Stage 1** | GPUI App Shell, Tokio `AppEvent` bridge, Theme Engine (5 presets), Pure GPUI primitives (`Button`, `Badge`, `Modal`, `Popover`, `Card`), Window Controls, `WelcomeView`, `Toasts` stack | Logic + UX `#[gpui::test]` pass; 4 ảnh Golden (`welcome_*`, `toasts_stack`) đạt Audit; Holdout H1.1–H1.3 pass |
| **Stage 2** | Header, Pure GPUI `TextInput` (IME tiếng Việt/UTF-8, cursor/selection, Filter DSL highlight), `autocomplete_popup`, `history_popup`, toolbar & log counter | Full IME/UTF-8 cursor tests pass; Autocomplete keyboard priority pass; Holdout H2.1–H2.3 pass |
| **Stage 3** | Pure GPUI `uniform_list` Virtualized `LogTable`, Custom `ScrollBar`, ANSI colors & highlights, Autoscroll Latch/Unlatch, Reverse Pagination, Column Resize/Drag-Reorder, Cell Context Menu | 100k dòng ANSI mượt `< 16.6ms`; Session isolation pass; Holdout H3.1–H3.4 pass |
| **Stage 4** | Log Detail Inspector (`fields`, `text_box`, cluster fields, copy/filter menu), `ProjectPicker`, DevContainer/Source Switcher, `MainMenu` + `ThemeSubmenu` | Overlay LIFO `Escape` pass; Holdout H4.1–H4.2 pass |
| **Stage 5** | Modals (`Launch`, `Columns`, `Keymap`, `KeyCustomizer`, `About`) + Full 36 `KeyAction` & multi-chord parity | Modal focus trap & chord conflict detection pass; Holdout H5.1–H5.2 pass |
| **Stage 6** | Remote Servers (`server_list`, `server_options`, `ssh_picker` interactive askpass, `wsl_picker`, `devcontainer_picker`, `folder_picker`) | Inline error banners & non-blocking probes pass; Holdout H6.1–H6.2 pass |
| **Stage 7** | Full Holdout Regression, Idle CPU/RAM & Frame-Time Benchmarks, 6-Target CI Build (`release.yml`), Swap Binary & Gỡ `egui` | 100% `213/213` parity items `verified`; 6 targets build sạch; Holdout H7.1–H7.2 pass |

---

## 5. Quy trình Vận hành Hàng ngày (SOP)

```bash
# 1. Xem tiến độ & mục parity còn thiếu
./.agents/scripts/harness.sh migration-status

# 2. (Oracle / Human - khi UNSEALED) Chuẩn bị conformance tests cho Stage N và kiểm chứng Red Check
./.agents/scripts/harness.sh verify-migration <N> --red-check

# 3. Khóa vùng Oracle/Test/egui trước khi thả Coder AI
./.agents/scripts/harness.sh migration-seal <N>

# 4. Chạy vòng lặp tự động (Coder <-> External Harness <-> Independent Auditor)
#    Gọi qua run_workflow: ScriptPath=".agents/workflows/gpui_migration_stage.py", Args={"stage": N, "max_rounds": 3}

# 5. Sau khi Auditor APPROVE và bạn test tay 5 phút xong, mở khóa thủ công từ terminal ngoài AI:
python3 .agents/scripts/verify_migration.py unseal
# -> Cập nhật trạng thái Stage N sang "done" trong migration_oracle/progress.json & commit.
```
