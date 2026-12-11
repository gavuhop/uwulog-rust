---
name: uwu-gpui-migration
description: >-
  Run, track, and audit the egui-to-pure-GPUI migration in uwulog-rust using the
  independent migration_oracle/, parity_manifest.json, repo-state Seal Lock hooks,
  verify_migration.py anti-cheat gate, and closed-loop gpui_migration_stage.py workflow.
  Activate whenever planning, implementing, testing, or auditing any GPUI migration stage.
---

# 🚀 `uwu-gpui-migration` — Pure GPUI Migration & Anti-Cheating Runbook

> **Reference Doc**: `.agents/docs/GPUI_MIGRATION_GUIDE.md`
> **Single Source of Truth**: `migration_oracle/progress.json` & `migration_oracle/parity_manifest.json`

---

## 1. Mandatory First Command (Never Guess Progress)

At the start of **every** migration session, run:

```bash
./.agents/scripts/harness.sh migration-status
```

This prints the active stage (`0..7`), overall & per-stage parity completion (`verified/done/total`), minimum executed test floor, and whether **Seal Lock** is active.

---

## 2. Architecture & Pure GPUI Rules

1. **Pure GPUI Only**: Build all UI primitives directly on `gpui` (no external component library wrappers such as `gpui-component`).
2. **Strangler Pattern (5-Tier DAG Strict)**:
   - Keep Tiers 0–2 and `uwu-core-workspace` untouched.
   - Keep `crates/ui_gui` (`egui`) intact as the Differential Oracle until Stage 7 cutover.
   - Share UI-agnostic state/actions/reducer/session/theme schema via `crates/ui_core`.
   - Implement GPUI presentation in `crates/ui_gpui` and feature-gated `gpui` adapters in `crates/core_keymap` & `crates/icons`.
3. **Zero-Cheat Implementation Discipline**:
   - **Never** leave `todo!()`, `unimplemented!()`, or `unreachable!()` in runtime code.
   - **Never** write wildcard `_ => {}` / `_ => ()` arms on `AppAction`, `AppEvent`, `OverlayLayer`, or `KeyAction`.
   - **Never** add `#[ignore]` or assertion-less test functions.
   - **Never** use raw color literals (`gpui::rgb(...)`, `gpui::hsla(...)`) in `views/` or `components/` — always read `theme::tokens`.
   - **Never** block the GPUI UI thread (offload I/O to Tokio and dispatch `AppEvent` -> `reducer::reduce` -> `cx.notify()`).

---

## 3. Separation of Powers & Seal Lock

| Role | Allowed Paths | Forbidden Paths |
| :--- | :--- | :--- |
| **Oracle / Test Author** *(unsealed)* | `migration_oracle/`, `crates/ui_conformance/` | Do not weaken existing tests |
| **Migrator / Coder** *(sealed)* | `crates/ui_gpui/`, `crates/ui_core/`, `crates/core_keymap/`, `crates/icons/` | **Blocked by Hook**: `migration_oracle/`, `crates/ui_conformance/`, `crates/ui_gui/`, `.agents/scripts/`, `.agents/hooks.json` |
| **Independent Auditor** *(clean context, read-only)* | Read-only inspection + verification commands | Must not edit source files |

- **Human-only Unseal**: When `seal.sealed == true`, AI agents cannot edit sealed files or run `unseal`. Only the developer unlocks via terminal: `python3 .agents/scripts/verify_migration.py unseal`.

---

## 4. Stage Execution & Closed-Loop Workflow

### Prepare Stage N (Oracle Mode — Unsealed)
1. Inspect Stage N items in `migration_oracle/parity_manifest.json`.
2. Add Logic Differential + `#[gpui::test]` UX conformance tests in `crates/ui_conformance/` and golden screenshots from `egui`.
3. Prove tests actually fail before coding (**Red Check**):
   ```bash
   ./.agents/scripts/harness.sh verify-migration <N> --red-check
   ```
4. Enable Seal Lock:
   ```bash
   ./.agents/scripts/harness.sh migration-seal <N>
   ```

### Run Autonomous Closed-Loop Migration (Sealed)
Invoke the multi-agent workflow with built-in context budgets and 5 circuit breakers:

```text
run_workflow(
  ScriptPath=".agents/workflows/gpui_migration_stage.py",
  Args={"stage": <N>, "max_rounds": 3}
)
```

Optional `focus_category` (e.g. `"view"`, `"app_action"`, `"component"`) can slice large stages (like Stage 3 Table or Stage 5 Modals) into smaller, lower-context chunks.

### Manual Verification Commands
```bash
./.agents/scripts/harness.sh migration-manifest --check-drift
./.agents/scripts/harness.sh migration-anticheat
./.agents/scripts/harness.sh verify-migration <N> --run-tests
./.agents/scripts/harness.sh check-arch
```
