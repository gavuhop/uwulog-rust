#!/usr/bin/env python3
"""
PreToolUse guard for `write_file` and `edit_file` in uwulog-rust (.agents/hooks.json).
1. Prevents plan/spec draft markdown files (e.g. plan.md, implementation_plan.md) from being
   written inside the git repository; they must be stored as Artifact Plans in artifactDirectoryPath.
2. Enforces GPUI Migration Seal Lock: when `migration_oracle/progress.json` has `seal.sealed == true`,
   blocks all write_file / edit_file calls targeting sealed oracle/conformance/egui/script paths.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path
from typing import Any, Dict, Optional

SCRIPTS_DIR = Path(__file__).resolve().parent.parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import ast_index
import verify_migration

PLAN_FILENAME_RE = re.compile(
    r"^(?:plan|implementation_plan|feature_plan|.*_plan|.*-plan)\.md$",
    re.IGNORECASE,
)


def _is_within(child: Path, parent: Path) -> bool:
    try:
        child.relative_to(parent)
        return True
    except ValueError:
        return False


def check_migration_seal(repo_root: Path, target: Path) -> Optional[str]:
    seal = verify_migration.load_seal_state(repo_root)
    if not verify_migration.is_seal_enforced_for_current_process(seal):
        return None

    stage = seal.get("sealed_stage")
    for raw_sp in seal.get("sealed_paths") or []:
        sp_clean = str(raw_sp).replace("\\", "/").strip()
        while sp_clean.startswith("./"):
            sp_clean = sp_clean[2:]
        sp_clean = sp_clean.lstrip("/")
        if not sp_clean:
            continue
        sealed_abs = (repo_root / sp_clean).resolve()
        if target == sealed_abs or _is_within(target, sealed_abs):
            rel = str(target.relative_to(repo_root)).replace("\\", "/")
            stage_label = f"Stage {stage}" if stage is not None else "active stage"
            return (
                f"Blocked by uwu-migration-seal ({stage_label}): '{rel}' is inside sealed path "
                f"'{sp_clean}'. Oracle, conformance tests, egui reference, and harness scripts are "
                "read-only while Seal Lock is active."
            )
    return None


def check_write_payload(payload: Dict[str, Any]) -> Optional[str]:
    tool_call = payload.get("toolCall") or {}
    args = tool_call.get("args") or {}
    raw_path = args.get("Path") or args.get("path")
    if not raw_path:
        return None

    cwd_raw = payload.get("cwd") or (payload.get("workspacePaths") or [None])[0]
    cwd_path = (
        Path(str(cwd_raw)).resolve()
        if cwd_raw
        else Path(__file__).resolve().parents[3].resolve()
    )
    repo_root = ast_index.find_repo_root(cwd_path)

    target = Path(str(raw_path))
    if not target.is_absolute():
        target = cwd_path / target
    target = target.resolve()

    artifact_dir_raw = payload.get("artifactDirectoryPath")
    if artifact_dir_raw:
        artifact_dir = Path(str(artifact_dir_raw)).resolve()
        if _is_within(target, artifact_dir):
            return None

    if not _is_within(target, repo_root):
        return None

    if PLAN_FILENAME_RE.match(target.name):
        rel = str(target.relative_to(repo_root)).replace("\\", "/")
        return (
            f"Blocked by uwu-write-guard: '{rel}' looks like a plan file inside the git repository. "
            "Save plans as user-facing Artifact Plans inside artifactDirectoryPath (with ArtifactMetadata), "
            "never inside the repository."
        )

    seal_reason = check_migration_seal(repo_root, target)
    if seal_reason:
        return seal_reason

    return None


def main() -> int:
    raw = sys.stdin.read().strip()
    if not raw:
        print(json.dumps({"decision": "allow"}))
        return 0

    try:
        payload = json.loads(raw)
    except json.JSONDecodeError:
        print(json.dumps({"decision": "allow"}))
        return 0

    if not isinstance(payload, dict):
        print(json.dumps({"decision": "allow"}))
        return 0

    reason = check_write_payload(payload)
    if reason:
        print(json.dumps({"decision": "deny", "reason": reason}, ensure_ascii=False))
        return 0

    print(json.dumps({"decision": "allow"}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
