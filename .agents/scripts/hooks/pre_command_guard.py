#!/usr/bin/env python3
"""
PreToolUse guard for `run_command` in uwulog-rust (.agents/hooks.json).
1. Blocks destructive shell commands (git reset --hard, git clean -f, force push, rm -rf critical dirs, cargo publish).
2. Enforces GPUI Migration Seal Lock: when `migration_oracle/progress.json` has `seal.sealed == true`,
   blocks AI attempts to run `unseal`, overwrite `parity_manifest.json --write`, or mutate any sealed path via shell.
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

DESTRUCTIVE_PATTERNS = [
    (r"\bgit\s+reset\s+--hard\b", "git reset --hard discards uncommitted work"),
    (r"\bgit\s+clean\b[^\n;|&]*(?:\s-[a-zA-Z]*f|\s--force\b)", "git clean -f/-fd/-df removes untracked files/directories"),
    (r"\bgit\s+push\b[^\n;|&]*(?:\s--force\b|\s-f\b)", "force-pushing requires explicit manual execution"),
    (
        r"\brm\s+(?:-[a-zA-Z]*[rR][a-zA-Z]*\s+|-[a-zA-Z]*f[a-zA-Z]*\s+|--(?:recursive|force)\s+)+"
        r"(?:/|\*|~|\.\.?|\.agents|crates)(?=/|\s|$|;|&|\||\"|')",
        "recursive/force delete targeting critical workspace or system paths",
    ),
    (r"\bcargo\s+publish\b", "cargo publish requires explicit manual release authorization"),
]

SEAL_MUTATING_PATTERNS = [
    r"(?:^|[^0-9])>{1,2}",
    r"\btee\b",
    r"\bsed\b[^\n;|&]*\s-[a-zA-Z]*i",
    r"\bperl\b[^\n;|&]*\s-[a-zA-Z]*i",
    r"\b(?:rm|mv|cp|truncate|touch|chmod|unlink|dd|patch|install)\b",
    r"\bgit\s+(?:checkout|restore|apply|rm|mv)\b",
    r"\bpython3?\b[^\n;|&]*(?:\s-c\b|<<)",
    r"\bnode\b[^\n;|&]*\s-e\b",
]


def check_command(cmd: str) -> Optional[str]:
    for pattern, reason in DESTRUCTIVE_PATTERNS:
        if re.search(pattern, cmd):
            return reason
    return None


def check_migration_seal_command(cmd: str, repo_root: Path) -> Optional[str]:
    seal = verify_migration.load_seal_state(repo_root)
    if not verify_migration.is_seal_enforced_for_current_process(seal):
        return None

    # 1. Never allow AI to unseal or overwrite manifest while sealed
    if re.search(r"\b(?:verify_migration\.py\b[^\n;|&]*\bunseal\b|migration-unseal\b)", cmd):
        return (
            "Seal Lock cannot be disabled by AI (`unseal` is human-only). "
            "Run manually in your terminal if you intend to open Oracle mode."
        )

    if re.search(
        r"\b(?:generate-manifest|migration-manifest)\b[^\n;|&]*--write\b",
        cmd,
    ):
        return "Overwriting parity_manifest.json (`--write`) is blocked while Seal Lock is active."

    # 2. Check if command references any sealed path AND performs a mutating shell operation
    sealed_tokens = []
    for raw_sp in seal.get("sealed_paths") or []:
        sp = str(raw_sp).replace("\\", "/").strip().strip("/")
        if sp:
            sealed_tokens.append(sp)

    hit_path = None
    for tok in sealed_tokens:
        if tok in cmd:
            hit_path = tok
            break

    if not hit_path:
        return None

    for pat in SEAL_MUTATING_PATTERNS:
        if re.search(pat, cmd):
            return (
                f"Mutating shell command targeting sealed path '{hit_path}' is blocked "
                "while GPUI Migration Seal Lock is active."
            )

    return None


def check_command_payload(payload: Dict[str, Any]) -> Optional[str]:
    tool_call = payload.get("toolCall") or {}
    args = tool_call.get("args") or {}
    cmd = str(args.get("CommandLine") or args.get("command") or "")
    if not cmd:
        return None

    destructive = check_command(cmd)
    if destructive:
        return f"Blocked by uwu-command-guard: {destructive}. Run manually if truly intended."

    cwd_raw = payload.get("cwd") or (payload.get("workspacePaths") or [None])[0]
    cwd_path = (
        Path(str(cwd_raw)).resolve()
        if cwd_raw
        else Path(__file__).resolve().parents[3].resolve()
    )
    repo_root = ast_index.find_repo_root(cwd_path)

    seal_reason = check_migration_seal_command(cmd, repo_root)
    if seal_reason:
        return f"Blocked by uwu-migration-seal: {seal_reason}"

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

    reason = check_command_payload(payload)
    if reason:
        print(json.dumps({"decision": "deny", "reason": reason}, ensure_ascii=False))
        return 0

    print(json.dumps({"decision": "allow"}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
