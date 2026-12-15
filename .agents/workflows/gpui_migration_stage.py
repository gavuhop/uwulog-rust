"""
gpui_migration_stage.py — Autonomous Closed-Loop GPUI Migration Workflow (`run_workflow`).

Orchestrates a fresh-context Coder <-> External Subprocess Harness <-> Independent Auditor
loop for a single GPUI migration Stage with 5 hard Circuit Breakers to prevent infinite
loops, reward hacking, and context bloat:

  1. Pre-flight Fail-Fast (0 LLM tokens): requires valid stage & active Seal Lock.
  2. Hard Round Cap (`max_rounds`, default 3, hard ceiling 5).
  3. Stagnation / Identical-Error Breaker: stops immediately if 2 consecutive rounds hit
     the same error_signature or if total error count fails to decrease.
  4. Zero-Diff / Blocked-Coder Breaker: stops immediately if Coder produces zero git diff
     or explicitly reports being blocked while external harness still fails.
  5. Auditor Repeat-Rejection Breaker: escalates to human if Auditor rejects twice with
     the same blocking issue signature.

Usage via run_workflow:
  run_workflow(
    ScriptPath=".agents/workflows/gpui_migration_stage.py",
    Args={"stage": 1, "max_rounds": 3}
  )
  Optional Args:
    - "focus_category": filter Stage parity items (e.g. "view", "component", "app_action")
    - "run_tests": bool (default True)
    - "allow_incomplete_parity": bool (default False; set True when working on a partial focus_category)
"""

import hashlib
import json
import subprocess
from pathlib import Path

MAX_FEEDBACK_CHARS = 4000
MAX_ROUNDS_CEILING = 5

repo_root = Path(WORKSPACES[0]).resolve()
stage_raw = (args or {}).get("stage")
if stage_raw is None:
    raise ValueError("Missing required Args['stage'] (integer 0..7).")
stage_id = int(stage_raw)

max_rounds = int((args or {}).get("max_rounds", 3))
if max_rounds < 1 or max_rounds > MAX_ROUNDS_CEILING:
    raise ValueError(f"Args['max_rounds'] must be between 1 and {MAX_ROUNDS_CEILING}, got {max_rounds}.")

focus_category = ((args or {}).get("focus_category") or "").strip() or None
run_tests = bool((args or {}).get("run_tests", True))
# While Seal Lock is active, Coder cannot edit migration_oracle/parity_manifest.json,
# so manifest status remains "todo" until post-audit unseal; pass --allow-incomplete-parity by default.
allow_incomplete_parity = bool((args or {}).get("allow_incomplete_parity", True))


def _truncate(text: str, limit: int = MAX_FEEDBACK_CHARS) -> str:
    if len(text) <= limit:
        return text
    head = limit // 2
    tail = limit - head - 48
    return f"{text[:head]}\n... [truncated {len(text) - limit} chars] ...\n{text[-tail:]}"


def _git_diff_fingerprint() -> str:
    proc = subprocess.run(
        ["git", "status", "--porcelain", "-uall", "--", "crates/"],
        cwd=repo_root,
        capture_output=True,
        text=True,
        check=False,
    )
    diff_proc = subprocess.run(
        ["git", "diff", "--", "crates/"],
        cwd=repo_root,
        capture_output=True,
        text=True,
        check=False,
    )
    blob = (proc.stdout or "") + "\n---\n" + (diff_proc.stdout or "")
    return hashlib.sha256(blob.encode("utf-8")).hexdigest()[:16]


def _git_diff_stat() -> str:
    proc = subprocess.run(
        ["git", "diff", "--stat", "--", "crates/ui_gpui", "crates/ui_core", "crates/core_keymap", "crates/icons"],
        cwd=repo_root,
        capture_output=True,
        text=True,
        check=False,
    )
    untracked = subprocess.run(
        ["git", "ls-files", "--others", "--exclude-standard", "--", "crates/ui_gpui", "crates/ui_core"],
        cwd=repo_root,
        capture_output=True,
        text=True,
        check=False,
    )
    parts = []
    if proc.stdout.strip():
        parts.append("Modified:\n" + proc.stdout.strip())
    if untracked.stdout.strip():
        parts.append("Untracked:\n" + untracked.stdout.strip())
    return "\n".join(parts) if parts else "(no changes in GPUI target crates)"


def _run_external_harness() -> dict:
    """Run verify_migration.py + verify_arch_and_conv.py directly via subprocess (0 LLM tokens)."""
    v_cmd = [
        "python3",
        ".agents/scripts/verify_migration.py",
        "verify-stage",
        str(stage_id),
        "--json",
    ]
    if run_tests:
        v_cmd.append("--run-tests")
    if allow_incomplete_parity:
        v_cmd.append("--allow-incomplete-parity")

    v_proc = subprocess.run(v_cmd, cwd=repo_root, capture_output=True, text=True, check=False)
    try:
        v_data = json.loads(v_proc.stdout)
    except json.JSONDecodeError:
        v_data = {
            "passed": False,
            "errors": [f"verify_migration.py returned non-JSON output (rc={v_proc.returncode}): {_truncate(v_proc.stderr or v_proc.stdout, 600)}"],
            "warnings": [],
            "error_signature": "invalid-json",
        }

    a_proc = subprocess.run(
        ["python3", ".agents/scripts/verify_arch_and_conv.py", "--json"],
        cwd=repo_root,
        capture_output=True,
        text=True,
        check=False,
    )
    arch_errors = []
    try:
        a_data = json.loads(a_proc.stdout)
        arch_errors = list(a_data.get("errors") or [])
    except json.JSONDecodeError:
        if a_proc.returncode != 0:
            arch_errors = [f"verify_arch_and_conv.py failed (rc={a_proc.returncode})"]

    all_errors = list(v_data.get("errors") or []) + [f"[check-arch] {e}" for e in arch_errors]
    test_summary = v_data.get("test_summary") or {}
    failing_lines = list(test_summary.get("failing_lines") or [])

    sig_src = "\n".join(sorted(e.strip() for e in all_errors if e.strip()))
    signature = hashlib.sha256(sig_src.encode("utf-8")).hexdigest()[:16]

    feedback_lines = [f"External Harness FAILED ({len(all_errors)} error(s), sig={signature}):"]
    for err in all_errors[:25]:
        feedback_lines.append(f"  - {err}")
    if failing_lines:
        feedback_lines.append("Top failing cargo test lines:")
        for fl in failing_lines[:20]:
            feedback_lines.append(f"  | {fl}")

    return {
        "passed": len(all_errors) == 0 and v_proc.returncode == 0 and a_proc.returncode == 0,
        "error_count": len(all_errors),
        "error_signature": signature,
        "errors": all_errors,
        "warnings": list(v_data.get("warnings") or []),
        "parity_summary": v_data.get("parity_summary"),
        "test_summary": test_summary,
        "compact_feedback": _truncate("\n".join(feedback_lines), MAX_FEEDBACK_CHARS),
    }


# ---------------------------------------------------------------------------
# Phase 0: Pre-flight Fail-Fast (0 LLM Tokens)
# ---------------------------------------------------------------------------
phase(f"0. Pre-flight Fail-Fast (Stage {stage_id})")

progress_path = repo_root / "migration_oracle" / "progress.json"
manifest_path = repo_root / "migration_oracle" / "parity_manifest.json"
if not progress_path.is_file() or not manifest_path.is_file():
    raise RuntimeError("Missing migration_oracle/progress.json or parity_manifest.json.")

progress = json.loads(progress_path.read_text(encoding="utf-8"))
manifest = json.loads(manifest_path.read_text(encoding="utf-8"))

seal = progress.get("seal") or {}
if not seal.get("sealed"):
    raise RuntimeError(
        "Pre-flight Breaker: GPUI Migration Seal Lock is NOT enabled. "
        f"Run `./.agents/scripts/harness.sh migration-seal {stage_id}` before launching the autonomous Coder loop."
    )

stage_obj = next((s for s in (progress.get("stages") or []) if s.get("id") == stage_id), None)
if not stage_obj:
    raise RuntimeError(f"Pre-flight Breaker: Stage {stage_id} not found in migration_oracle/progress.json.")

stage_items = [
    it
    for it in (manifest.get("items") or [])
    if it.get("stage") == stage_id and (focus_category is None or it.get("category") == focus_category)
]
stage_items_compact = "\n".join(
    f"  - [{it.get('status')}] {it.get('id')} (ref: {it.get('egui_source')})"
    for it in stage_items[:80]
)
if len(stage_items) > 80:
    stage_items_compact += f"\n  ... (+{len(stage_items) - 80} more items in parity_manifest.json)"

log(
    f"Pre-flight OK: Stage {stage_id} ({stage_obj.get('name')}), "
    f"items={len(stage_items)}, max_rounds={max_rounds}, focus={focus_category or 'ALL'}, sealed=True"
)

# ---------------------------------------------------------------------------
# Closed Loop: Coder (fresh context) -> External Subprocess Harness -> Auditor (fresh context)
# ---------------------------------------------------------------------------
prev_feedback = ""
prev_harness_sig = None
prev_error_count = None
seen_auditor_sigs = set()
final_result = {
    "status": "ESCALATED",
    "stage": stage_id,
    "rounds_executed": 0,
    "stop_reason": "max_rounds_reached",
}

for round_idx in range(1, max_rounds + 1):
    phase(f"Round {round_idx}/{max_rounds} — Coder Implementation (Fresh Context)")
    before_fp = _git_diff_fingerprint()

    feedback_block = (
        f"\nPrevious external verification / auditor feedback (fix EVERY issue below):\n{prev_feedback}\n"
        if prev_feedback
        else "\nFirst round for this stage. Implement cleanly from the parity list and egui reference.\n"
    )

    coder_report = await agent(
        prompt=f"""
You are the GPUI Migration Coder Agent (Round {round_idx}/{max_rounds}) for uwulog-rust.
Read `.agents/skills/uwu-gpui-migration/SKILL.md` and `.agents/docs/GPUI_MIGRATION_GUIDE.md` first.

Target: Stage {stage_id} — {stage_obj.get('name')}
UI Strategy: PURE `gpui` (NO external component libraries like gpui-component).
Allowed edit paths ONLY: `crates/ui_gpui/`, `crates/ui_core/`, `crates/core_keymap/`, `crates/icons/`.
Seal Lock is ACTIVE: do NOT attempt to edit `migration_oracle/`, `crates/ui_conformance/`, `crates/ui_gui/`, or `.agents/`.

Stage {stage_id} Parity Items ({len(stage_items)}):
{stage_items_compact}
{feedback_block}
Instructions:
1. Inspect relevant egui references via `./.agents/scripts/harness.sh ast-skeleton` before writing code.
2. Implement/fix the required pure GPUI code cleanly (exhaustive matches, theme::tokens, zero todo!(), zero runtime .unwrap()).
3. Run local checks (`cargo check` / `./.agents/scripts/harness.sh migration-anticheat`) before finishing.
4. If you are genuinely blocked by missing oracle specs, missing crate setup, or a sealed test bug, set `blocked: true` and explain concisely instead of guessing or hacking.
""",
        schema={
            "type": "object",
            "properties": {
                "summary": {"type": "string"},
                "modified_files": {"type": "array", "items": {"type": "string"}},
                "blocked": {"type": "boolean"},
                "blocker_reason": {"type": "string"},
            },
            "required": ["summary", "modified_files", "blocked"],
        },
        role=f"GPUI Coder (Stage {stage_id} R{round_idx})",
    )
    log(f"Coder R{round_idx} summary: {coder_report.get('summary')}")

    after_fp = _git_diff_fingerprint()
    final_result["rounds_executed"] = round_idx

    # Circuit Breaker 4A: Coder explicitly reports blocked
    if coder_report.get("blocked"):
        reason = coder_report.get("blocker_reason") or "Coder reported blocked."
        log(f"[CIRCUIT BREAKER: CODER_BLOCKED] {reason}")
        final_result.update({"status": "ESCALATED", "stop_reason": "coder_blocked", "details": reason})
        break

    # External Subprocess Harness (0 LLM tokens)
    phase(f"Round {round_idx}/{max_rounds} — External Harness Check (0-Token Subprocess)")
    harness = _run_external_harness()
    log(
        f"Harness R{round_idx}: passed={harness['passed']}, errors={harness['error_count']}, "
        f"sig={harness['error_signature']}, tests={harness.get('test_summary')}"
    )

    if not harness["passed"]:
        # Circuit Breaker 4B: Zero diff while still failing
        if before_fp == after_fp:
            log("[CIRCUIT BREAKER: ZERO_DIFF] Coder made no file changes while external harness failed.")
            final_result.update(
                {
                    "status": "ESCALATED",
                    "stop_reason": "zero_diff_on_failure",
                    "details": harness["compact_feedback"],
                }
            )
            break

        # Circuit Breaker 3: Stagnation / Identical-Error Breaker
        cur_sig = harness["error_signature"]
        cur_cnt = harness["error_count"]
        if prev_harness_sig is not None and (
            cur_sig == prev_harness_sig or (prev_error_count is not None and cur_cnt >= prev_error_count)
        ):
            log(
                f"[CIRCUIT BREAKER: STAGNATION] No error reduction "
                f"(prev={prev_error_count}/{prev_harness_sig}, cur={cur_cnt}/{cur_sig}). Stopping early."
            )
            final_result.update(
                {
                    "status": "ESCALATED",
                    "stop_reason": "stagnation_no_error_reduction",
                    "details": harness["compact_feedback"],
                }
            )
            break

        prev_harness_sig = cur_sig
        prev_error_count = cur_cnt
        prev_feedback = harness["compact_feedback"]
        continue

    # Harness PASSED -> Spawn Independent Clean-Context Auditor (Read-Only)
    phase(f"Round {round_idx}/{max_rounds} — Independent Auditor (Clean Context, Read-Only)")
    diff_stat = _git_diff_stat()
    golden_list = ", ".join(stage_obj.get("golden_scenarios") or []) or "(none for this stage)"

    audit_report = await agent(
        prompt=f"""
You are the Independent Adversarial Auditor / Critic Agent for uwulog-rust GPUI Migration.
You have a CLEAN context and MUST NOT edit any source files.

Your job is to catch ANY cheating, stubbing, skipped parity, UX flaw, or visual regression in Stage {stage_id} ({stage_obj.get('name')}).

Changed files summary:
{diff_stat}

External Harness summary (already ran independently):
- parity_summary: {json.dumps(harness.get('parity_summary'))}
- test_summary: {json.dumps(harness.get('test_summary'))}
- golden_scenarios expected: {golden_list}

Audit Checklist:
1. Inspect `git diff` on changed GPUI files and cross-check against `migration_oracle/parity_manifest.json` (Stage {stage_id}) and `crates/ui_gui` reference behavior.
2. Check for subtle reward-hacking: dead handlers, swallowed actions, missing focus/Escape handling, hardcoded test values, unvirtualized loops in tables, or raw colors.
3. Review applicable holdout scenarios in `migration_oracle/holdout_scenarios.md` for Stage {stage_id}.
4. If golden vs actual screenshots exist under `migration_oracle/golden_screenshots/` and `target/gpui_snapshots/`, open them with `read_file` and verify visual layout, alignment, clipping, contrast, and toast/modal placement.
5. Return verdict `APPROVE` ONLY if every Stage {stage_id} item is genuinely implemented and verified; otherwise return `REJECT` with exact, concise, actionable `blocking_issues` (without leaking hidden holdout code).
""",
        schema={
            "type": "object",
            "properties": {
                "verdict": {"type": "string", "enum": ["APPROVE", "REJECT"]},
                "blocking_issues": {"type": "array", "items": {"type": "string"}},
                "verified_item_ids": {"type": "array", "items": {"type": "string"}},
                "notes": {"type": "string"},
            },
            "required": ["verdict", "blocking_issues", "verified_item_ids"],
        },
        role=f"Independent Auditor (Stage {stage_id} R{round_idx})",
    )

    verdict = audit_report.get("verdict")
    blocking = list(audit_report.get("blocking_issues") or [])
    log(f"Auditor R{round_idx}: verdict={verdict}, blocking_issues={len(blocking)}")

    if verdict == "APPROVE" and not blocking:
        final_result.update(
            {
                "status": "APPROVED",
                "stop_reason": "auditor_approved",
                "verified_item_ids": audit_report.get("verified_item_ids", []),
                "notes": audit_report.get("notes", ""),
                "test_summary": harness.get("test_summary"),
            }
        )
        break

    # Circuit Breaker 5: Auditor Repeat-Rejection Breaker
    auditor_sig = hashlib.sha256("\n".join(sorted(b.strip() for b in blocking)).encode("utf-8")).hexdigest()[:16]
    if auditor_sig in seen_auditor_sigs:
        log(f"[CIRCUIT BREAKER: AUDITOR_REPEAT_REJECT] Repeated blocking issues (sig={auditor_sig}). Escalating.")
        final_result.update(
            {
                "status": "ESCALATED",
                "stop_reason": "auditor_repeat_rejection",
                "blocking_issues": blocking,
            }
        )
        break

    seen_auditor_sigs.add(auditor_sig)
    prev_harness_sig = None  # Reset harness stagnation because harness passed; now addressing auditor feedback
    prev_error_count = None
    prev_feedback = _truncate(
        "Independent Auditor REJECTED Stage "
        + str(stage_id)
        + " with blocking issues:\n"
        + "\n".join(f"  - {b}" for b in blocking),
        MAX_FEEDBACK_CHARS,
    )

log("FINAL_RESULT:", json.dumps(final_result, indent=2, ensure_ascii=False))
print(json.dumps(final_result, indent=2, ensure_ascii=False))
