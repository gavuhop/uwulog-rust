#!/usr/bin/env python3
"""
verify_migration.py — External Verification, Parity Manifest & Anti-Cheat Gate
for the uwulog-rust `egui` -> pure `gpui` migration.

Subcommands:
  status [--json]
      Show stage progress, parity completion %, and seal lock state.
  generate-manifest [--write | --check-drift] [--json]
      Deterministically extract AppAction, AppEvent, OverlayLayer, KeyAction,
      KeyContext, Theme presets, SVG icons, and egui views/components into
      migration_oracle/parity_manifest.json.
  scan-anticheat [--target crates/ui_gpui] [--json]
      Static AST/token anti-cheat scan (todo!/unimplemented!, wildcard action
      swallowing, #[ignore], raw colors in views, empty tests, hardcoded fixtures).
  verify-stage <N> [--run-tests] [--red-check] [--allow-incomplete-parity] [--json]
      Run external Stage N verification gate (manifest drift, DAG, anti-cheat,
      parity coverage, optional cargo test execution + executed-test floor).
  seal --stage <N>
      Enable repo-state Seal Lock in migration_oracle/progress.json.
  unseal
      Disable Seal Lock (blocked for AI via pre_command_guard.py; human-only).
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from typing import Any, Dict, List, Optional, Sequence, Set, Tuple

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import ast_index
import verify_arch_and_conv

ORACLE_DIR_REL = "migration_oracle"
PROGRESS_FILE_REL = "migration_oracle/progress.json"
MANIFEST_FILE_REL = "migration_oracle/parity_manifest.json"

DEFAULT_SEALED_PATHS = [
    "migration_oracle/",
    "crates/ui_conformance/",
    "crates/ui_gui/",
    ".agents/scripts/",
    ".agents/hooks.json",
]

TEST_RESULT_RE = re.compile(
    r"test result:\s+(ok|FAILED)\.\s+(\d+)\s+passed;\s+(\d+)\s+failed;\s+(\d+)\s+ignored;"
)

RAW_COLOR_RE = re.compile(
    r"\b(?:gpui::(?:rgb|rgba|hsla)|(?:rgb|rgba)\(\s*0x[0-9a-fA-F_]+|hsla\(\s*\d)"
)

FIXTURE_HARDCODE_MARKERS = (
    '"Test Project"',
    '"UWU_TEST_FIXTURE_"',
)

GUARDED_MATCH_ENUMS = ("AppAction", "AppEvent", "OverlayLayer", "KeyAction")


def load_json_file(path: Path) -> Optional[Dict[str, Any]]:
    if not path.is_file():
        return None
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else None
    except (OSError, json.JSONDecodeError):
        return None


def load_seal_state(repo_root: Path) -> Dict[str, Any]:
    """Read seal lock configuration from migration_oracle/progress.json (fail-open if absent)."""
    default_state = {
        "sealed": False,
        "sealed_stage": None,
        "sealed_at": None,
        "owner_pane_key": None,
        "sealed_paths": list(DEFAULT_SEALED_PATHS),
    }
    progress = load_json_file(repo_root / PROGRESS_FILE_REL)
    if not progress:
        return default_state
    seal = progress.get("seal")
    if not isinstance(seal, dict):
        return default_state
    raw_paths = seal.get("sealed_paths")
    paths = (
        [str(p).replace("\\", "/") for p in raw_paths if isinstance(p, str) and p.strip()]
        if isinstance(raw_paths, list)
        else list(DEFAULT_SEALED_PATHS)
    )
    owner = seal.get("owner_pane_key")
    owner_str = str(owner).strip() if isinstance(owner, str) and owner.strip() else None
    return {
        "sealed": bool(seal.get("sealed", False)),
        "sealed_stage": seal.get("sealed_stage"),
        "sealed_at": seal.get("sealed_at"),
        "owner_pane_key": owner_str,
        "sealed_paths": paths,
    }


def is_seal_enforced_for_current_process(seal: Dict[str, Any]) -> bool:
    """Return True if Seal Lock blocks the current process/agent pane.

    When `owner_pane_key` is set (Orca Coordinator mode), only sessions with a
    different (or absent) `ORCA_PANE_KEY` — i.e., spawned Coder/Auditor workers —
    are sealed; the owning Coordinator pane may unseal and advance stages.
    When `owner_pane_key` is None (manual strict seal), every AI session is sealed.
    """
    if not seal.get("sealed"):
        return False
    owner = seal.get("owner_pane_key")
    if not owner:
        return True
    current_pane = (os.environ.get("ORCA_PANE_KEY") or "").strip()
    return current_pane != owner


# ---------------------------------------------------------------------------
# Parity Manifest Extraction from Live egui Oracle
# ---------------------------------------------------------------------------


def _extract_enum_variants(src: str, enum_name: str) -> List[str]:
    pattern = re.compile(rf"pub\s+enum\s+{re.escape(enum_name)}\s*\{{")
    m = pattern.search(src)
    if not m:
        return []
    brace_start = m.end() - 1
    depth = 0
    end_idx = brace_start
    for i in range(brace_start, len(src)):
        ch = src[i]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                end_idx = i
                break
    body = src[brace_start + 1 : end_idx]

    # Strip line/block comments and nested {...} / (...) payloads
    body = re.sub(r"//[^\n]*", "", body)
    body = re.sub(r"/\*.*?\*/", "", body, flags=re.S)

    variants: List[str] = []
    cur: List[str] = []
    paren_d = 0
    brace_d = 0
    bracket_d = 0
    for ch in body:
        if ch == "(":
            paren_d += 1
            continue
        if ch == ")":
            paren_d = max(0, paren_d - 1)
            continue
        if ch == "{":
            brace_d += 1
            continue
        if ch == "}":
            brace_d = max(0, brace_d - 1)
            continue
        if ch == "[":
            bracket_d += 1
            continue
        if ch == "]":
            bracket_d = max(0, bracket_d - 1)
            continue
        if paren_d or brace_d or bracket_d:
            continue
        if ch == ",":
            token = "".join(cur).strip()
            cur = []
            if token:
                # Strip attributes like #[default]
                token = re.sub(r"#\[[^\]]*\]", "", token).strip()
                m_var = re.match(r"^([A-Z][A-Za-z0-9_]*)", token)
                if m_var:
                    variants.append(m_var.group(1))
        else:
            cur.append(ch)
    tail = "".join(cur).strip()
    if tail:
        tail = re.sub(r"#\[[^\]]*\]", "", tail).strip()
        m_var = re.match(r"^([A-Z][A-Za-z0-9_]*)", tail)
        if m_var:
            variants.append(m_var.group(1))
    return variants


def _stage_for_app_action(name: str) -> int:
    if name in {"QuitApp", "SwitchTheme", "DismissTopLayer"}:
        return 1
    if name in {
        "FocusSearch",
        "ToggleSearchHistory",
        "ApplyFilterTerm",
        "ExcludeFilterTerm",
        "ClearQuery",
        "CommitSearch",
        "AutocompleteNext",
        "AutocompletePrev",
        "AutocompleteConfirm",
        "DismissFieldWarnings",
        "StartSource",
        "StopSource",
        "RestartSource",
    }:
        return 2
    if name in {
        "SelectLog",
        "NavigateUp",
        "NavigateDown",
        "ScrollTableLeft",
        "ScrollTableRight",
        "ScrollTableLeftMost",
        "PageUp",
        "PageDown",
        "ScrollToTop",
        "ScrollToBottom",
        "CopySelectedLog",
        "SwitchTab",
        "ToggleStreamView",
        "ToggleRowHighlight",
        "ToggleTermHighlight",
        "ClearAllHighlights",
        "ToggleLatch",
        "Unlatch",
        "Latch",
        "RefreshUnfilteredSnapshot",
        "OpenUnfilteredStream",
        "ViewRawContext",
        "CloseUnfilteredStream",
        "FocusInMainAndClearFilter",
        "LoadOlderLogs",
    }:
        return 3
    if name in {
        "SwitchSession",
        "CloseSession",
        "CycleSession",
        "OpenWorkspace",
        "OpenContainerLogSession",
        "OpenWorkspaceInNewWindow",
        "OpenSessionInNewWindow",
        "LoadWorkspace",
        "DeleteWorkspace",
        "ToggleProjectPicker",
        "CloseProjectPicker",
        "ToggleSourceSwitcher",
        "CloseSourceSwitcher",
        "ToggleMainMenu",
        "CloseMainMenu",
    }:
        return 4
    if name in {
        "OpenLaunchModal",
        "CloseLaunchModal",
        "ApplyLaunchModal",
        "OpenColumnsModal",
        "CloseColumnsModal",
        "ApplyColumnsModal",
        "OpenAboutModal",
        "CloseAboutModal",
        "OpenKeymapModal",
        "CloseKeymapModal",
        "ApplyKeymapModal",
    }:
        return 5
    if name in {
        "OpenRemoteServersModal",
        "CloseRemoteServersModal",
        "ToggleRemoteServersModal",
    }:
        return 6
    return 1


def _stage_for_app_event(name: str) -> int:
    if name in {"SearchResultsReady", "SearchCountUpdated"}:
        return 2
    return 3


def _stage_for_overlay(name: str) -> int:
    mapping = {
        "MainMenu": 4,
        "ThemeSubmenu": 4,
        "ProjectPicker": 4,
        "SourceSwitcher": 4,
        "AboutModal": 5,
        "LaunchModal": 5,
        "ColumnsModal": 5,
        "KeymapModal": 5,
        "RemoteServersModal": 6,
    }
    return mapping.get(name, 5)


def _stage_for_view_or_component(rel_path: str) -> int:
    if rel_path.startswith("crates/ui_gui/src/components/ui/"):
        if rel_path.endswith("input.rs"):
            return 2
        return 1
    if rel_path.startswith("crates/ui_gui/src/components/"):
        if rel_path.endswith("menu_popup.rs"):
            return 4
        return 2
    if rel_path.startswith("crates/ui_gui/src/views/welcome.rs") or rel_path.startswith(
        "crates/ui_gui/src/views/toasts.rs"
    ):
        return 1
    if rel_path.startswith("crates/ui_gui/src/views/header/window_controls/"):
        return 1
    if rel_path.startswith("crates/ui_gui/src/views/header/devcontainer.rs"):
        return 4
    if rel_path.startswith("crates/ui_gui/src/views/header/"):
        return 2
    if rel_path.startswith("crates/ui_gui/src/views/table/"):
        return 3
    if rel_path.startswith("crates/ui_gui/src/views/detail/"):
        return 4
    if rel_path.startswith("crates/ui_gui/src/views/modals/project_picker.rs"):
        return 4
    if rel_path.startswith("crates/ui_gui/src/views/modals/"):
        return 5
    if rel_path.startswith("crates/ui_gui/src/views/remote_servers/"):
        return 6
    return 1


def extract_parity_items(repo_root: Path) -> List[Dict[str, Any]]:
    """Extract a deterministic, complete parity inventory from the live egui codebase."""
    items: List[Dict[str, Any]] = []

    def add_item(
        item_id: str,
        category: str,
        name: str,
        egui_source: str,
        stage: int,
    ) -> None:
        items.append(
            {
                "id": item_id,
                "category": category,
                "name": name,
                "egui_source": egui_source,
                "stage": stage,
                "status": "todo",
                "gpui_target": None,
                "logic_test": None,
                "ux_test": None,
                "visual_case": None,
            }
        )

    # 1. AppAction & AppEvent (prefer shared ui_core once extracted, fallback ui_gui)
    actions_rel = (
        "crates/ui_core/src/actions.rs"
        if (repo_root / "crates/ui_core/src/actions.rs").is_file()
        else "crates/ui_gui/src/actions/mod.rs"
    )
    actions_file = repo_root / actions_rel
    if actions_file.is_file():
        actions_src = actions_file.read_text(encoding="utf-8", errors="replace")
        for var in _extract_enum_variants(actions_src, "AppAction"):
            add_item(
                f"app_action::{var}",
                "app_action",
                var,
                actions_rel,
                _stage_for_app_action(var),
            )
        for var in _extract_enum_variants(actions_src, "AppEvent"):
            add_item(
                f"app_event::{var}",
                "app_event",
                var,
                actions_rel,
                _stage_for_app_event(var),
            )

    # 2. OverlayLayer
    overlay_rel = (
        "crates/ui_core/src/overlay.rs"
        if (repo_root / "crates/ui_core/src/overlay.rs").is_file()
        else "crates/ui_gui/src/overlay.rs"
    )
    overlay_file = repo_root / overlay_rel
    if overlay_file.is_file():
        overlay_src = overlay_file.read_text(encoding="utf-8", errors="replace")
        for var in _extract_enum_variants(overlay_src, "OverlayLayer"):
            add_item(
                f"overlay::{var}",
                "overlay_layer",
                var,
                overlay_rel,
                _stage_for_overlay(var),
            )

    # 3. KeyAction & KeyContext
    key_action_rel = "crates/core_keymap/src/action.rs"
    key_action_file = repo_root / key_action_rel
    if key_action_file.is_file():
        ka_src = key_action_file.read_text(encoding="utf-8", errors="replace")
        m_act = re.search(r"define_actions!\s*\{(.*?)\n\}", ka_src, re.S)
        if m_act:
            for var, _canonical, _aliases in re.findall(
                r'(\w+)\s*=>\s*\("([^"]+)",\s*\[(.*?)\]\)',
                m_act.group(1),
                re.S,
            ):
                add_item(f"key_action::{var}", "key_action", var, key_action_rel, 5)

    key_ctx_rel = "crates/core_keymap/src/context.rs"
    key_ctx_file = repo_root / key_ctx_rel
    if key_ctx_file.is_file():
        kc_src = key_ctx_file.read_text(encoding="utf-8", errors="replace")
        m_ctx = re.search(
            r"ALL_BUILTIN_CONTEXTS:\s*&\[KeyContext\]\s*=\s*&\[(.*?)\];",
            kc_src,
            re.S,
        )
        if m_ctx:
            for ctx_name in re.findall(r"KeyContext::(\w+)", m_ctx.group(1)):
                add_item(f"key_context::{ctx_name}", "key_context", ctx_name, key_ctx_rel, 0)

    # 4. Theme Presets (prefer shared ui_core once extracted, fallback ui_gui)
    presets_rel = (
        "crates/ui_core/src/theme/presets.rs"
        if (repo_root / "crates/ui_core/src/theme/presets.rs").is_file()
        else "crates/ui_gui/src/theme/presets.rs"
    )
    presets_file = repo_root / presets_rel
    if presets_file.is_file():
        presets_src = presets_file.read_text(encoding="utf-8", errors="replace")
        for fn_name in re.findall(r"pub\s+fn\s+(\w+)\s*\(\)\s*->\s*Theme(?:<[^>]+>)?", presets_src):
            add_item(f"theme_preset::{fn_name}", "theme_preset", fn_name, presets_rel, 1)

    # 5. SVG Icons
    icons_dir = repo_root / "assets" / "icons"
    if icons_dir.is_dir():
        for svg in sorted(icons_dir.glob("*.svg")):
            icon_name = svg.stem
            add_item(
                f"icon::{icon_name}",
                "icon",
                icon_name,
                f"assets/icons/{svg.name}",
                0,
            )

    # 6. Views & Components (excluding pure test files)
    for sub in ("views", "components"):
        base_dir = repo_root / "crates" / "ui_gui" / "src" / sub
        if not base_dir.is_dir():
            continue
        for rs_file in sorted(base_dir.rglob("*.rs")):
            if rs_file.name == "tests.rs" or "tests" in rs_file.parts:
                continue
            rel = str(rs_file.relative_to(repo_root)).replace("\\", "/")
            # Skip trivial barrel mod.rs files (< 25 lines with only mod/pub use)
            if rs_file.name == "mod.rs":
                lines = rs_file.read_text(encoding="utf-8", errors="replace").splitlines()
                if len(lines) < 25 and not any("pub fn " in ln or "pub struct " in ln for ln in lines):
                    continue
            short_name = str(rs_file.relative_to(base_dir)).replace("\\", "/").removesuffix(".rs")
            cat = "view" if sub == "views" else "component"
            add_item(
                f"{cat}::{short_name}",
                cat,
                short_name,
                rel,
                _stage_for_view_or_component(rel),
            )

    items.sort(key=lambda it: (it["stage"], it["category"], it["id"]))
    return items


def merge_manifest_items(
    fresh_items: List[Dict[str, Any]],
    existing_manifest: Optional[Dict[str, Any]],
) -> List[Dict[str, Any]]:
    """Preserve verified/implemented progress fields when refreshing manifest from egui."""
    prev_by_id: Dict[str, Dict[str, Any]] = {}
    if existing_manifest and isinstance(existing_manifest.get("items"), list):
        for entry in existing_manifest["items"]:
            if isinstance(entry, dict) and isinstance(entry.get("id"), str):
                prev_by_id[entry["id"]] = entry

    merged: List[Dict[str, Any]] = []
    for item in fresh_items:
        prev = prev_by_id.get(item["id"])
        if prev:
            for field in ("status", "gpui_target", "logic_test", "ux_test", "visual_case"):
                if field in prev:
                    item[field] = prev[field]
        merged.append(item)
    return merged


def build_manifest_document(
    repo_root: Path,
    existing_manifest: Optional[Dict[str, Any]] = None,
) -> Dict[str, Any]:
    fresh = extract_parity_items(repo_root)
    merged = merge_manifest_items(fresh, existing_manifest)

    counts_by_category: Dict[str, int] = {}
    counts_by_stage: Dict[str, int] = {}
    for item in merged:
        cat = str(item["category"])
        st = str(item["stage"])
        counts_by_category[cat] = counts_by_category.get(cat, 0) + 1
        counts_by_stage[st] = counts_by_stage.get(st, 0) + 1

    return {
        "schema_version": 1,
        "ui_strategy": "pure-gpui",
        "oracle_source": "crates/ui_gui",
        "total_items": len(merged),
        "counts_by_category": dict(sorted(counts_by_category.items())),
        "counts_by_stage": dict(sorted(counts_by_stage.items(), key=lambda kv: int(kv[0]))),
        "items": merged,
    }


def check_manifest_drift(repo_root: Path) -> Tuple[List[str], List[str]]:
    """Return (missing_ids_in_manifest, stale_ids_in_manifest)."""
    manifest_path = repo_root / MANIFEST_FILE_REL
    existing = load_json_file(manifest_path)
    if not existing or not isinstance(existing.get("items"), list):
        return (["<parity_manifest.json missing or invalid>"], [])

    fresh_ids = {it["id"] for it in extract_parity_items(repo_root)}
    existing_ids = {
        str(it["id"])
        for it in existing["items"]
        if isinstance(it, dict) and isinstance(it.get("id"), str)
    }
    missing = sorted(fresh_ids - existing_ids)
    stale = sorted(existing_ids - fresh_ids)
    # Post-cutover (Stage 7): once crates/ui_gui is removed, historical view::/component::
    # oracle entries in parity_manifest.json are preserved as a permanent audit record.
    if not (repo_root / "crates" / "ui_gui").is_dir():
        stale = [sid for sid in stale if not sid.startswith(("view::", "component::"))]
    return missing, stale


# ---------------------------------------------------------------------------
# AST / Token Anti-Cheat Scanner
# ---------------------------------------------------------------------------


def _in_ranges(line_no: int, ranges: Sequence[Tuple[int, int]]) -> bool:
    return any(s <= line_no <= e for s, e in ranges)


def _find_matching_brace_line(lines: Sequence[str], start_idx: int) -> int:
    depth = 0
    started = False
    for idx in range(start_idx, len(lines)):
        # Strip inline comments crudely for brace tracking
        code = re.sub(r"//.*", "", lines[idx])
        for ch in code:
            if ch == "{":
                depth += 1
                started = True
            elif ch == "}":
                depth -= 1
                if started and depth == 0:
                    return idx
    return len(lines) - 1


def scan_rust_file_anticheat(
    rel_path: str,
    src: str,
    check_production_rules: bool = True,
) -> List[Dict[str, Any]]:
    """Scan a single Rust file for anti-cheating violations."""
    violations: List[Dict[str, Any]] = []
    lines = src.splitlines()
    tokens = ast_index.tokenize_rust(src)
    test_ranges = ast_index.get_test_line_ranges(src)

    # 1. Runtime todo! / unimplemented! / unreachable! outside #[cfg(test)]
    if check_production_rules:
        for i, tok in enumerate(tokens):
            if (
                tok.kind == "IDENT"
                and tok.text in ("todo", "unimplemented", "unreachable")
                and i + 1 < len(tokens)
                and tokens[i + 1].text == "!"
                and not _in_ranges(tok.line, test_ranges)
            ):
                violations.append(
                    {
                        "rule": "no_todo_stubs",
                        "file": rel_path,
                        "line": tok.line,
                        "message": f"Forbidden `{tok.text}!()` stub in non-test runtime code.",
                    }
                )

    # 2. #[ignore] anywhere in GPUI / conformance crates
    for idx, raw_line in enumerate(lines, start=1):
        stripped = raw_line.strip()
        if re.search(r"#\[\s*ignore(?:\s*=|\s*\])", stripped):
            violations.append(
                {
                    "rule": "no_ignored_tests",
                    "file": rel_path,
                    "line": idx,
                    "message": "Forbidden `#[ignore]` attribute in GPUI/conformance code.",
                }
            )

    # 3. Wildcard `_ => {}` / `_ => ()` swallowing guarded enum matches
    if check_production_rules:
        for idx, raw_line in enumerate(lines):
            if _in_ranges(idx + 1, test_ranges):
                continue
            if re.search(r"\bmatch\b", raw_line):
                end_idx = _find_matching_brace_line(lines, idx)
                block = "\n".join(lines[idx : end_idx + 1])
                mentions_guarded = any(enum_name in block for enum_name in GUARDED_MATCH_ENUMS)
                if not mentions_guarded:
                    continue
                for arm_idx in range(idx + 1, end_idx + 1):
                    arm_code = re.sub(r"//.*", "", lines[arm_idx]).strip()
                    if re.match(r"^_\s*=>\s*(?:\{\s*\}|\(\s*\)|return\s*;?|continue\s*;?)\s*,?$", arm_code):
                        violations.append(
                            {
                                "rule": "no_wildcard_action_swallow",
                                "file": rel_path,
                                "line": arm_idx + 1,
                                "message": (
                                    "Forbidden wildcard `_ => {}` swallowing a guarded enum match "
                                    "(use exhaustive match for AppAction/AppEvent/OverlayLayer/KeyAction)."
                                ),
                            }
                        )

    # 4. Raw colors in views/ or components/ (outside theme/ and window_controls/)
    norm = rel_path.replace("\\", "/")
    is_ui_view_or_comp = (
        ("/src/views/" in norm or "/src/components/" in norm)
        and "/theme/" not in norm
        and "/window_controls/" not in norm
    )
    if check_production_rules and is_ui_view_or_comp:
        for idx, raw_line in enumerate(lines, start=1):
            if _in_ranges(idx, test_ranges):
                continue
            code = re.sub(r"//.*", "", raw_line)
            if RAW_COLOR_RE.search(code):
                violations.append(
                    {
                        "rule": "no_raw_colors_in_views",
                        "file": rel_path,
                        "line": idx,
                        "message": "Raw GPUI color literal in views/components; use theme::tokens instead.",
                    }
                )

    # 5. Hardcoded test fixture strings in production code
    if check_production_rules and not norm.startswith("crates/ui_conformance/"):
        for idx, raw_line in enumerate(lines, start=1):
            if _in_ranges(idx, test_ranges):
                continue
            code = re.sub(r"//.*", "", raw_line)
            for marker in FIXTURE_HARDCODE_MARKERS:
                if marker in code:
                    violations.append(
                        {
                            "rule": "no_hardcoded_test_fixtures",
                            "file": rel_path,
                            "line": idx,
                            "message": f"Hardcoded test fixture literal {marker} found in production code.",
                        }
                    )

    # 6. Empty #[test] / #[gpui::test] functions without assertions
    idx = 0
    while idx < len(lines):
        stripped = lines[idx].strip()
        if re.match(r"^#\[(?:gpui::test|tokio::test|test)(?:\(.*\))?\]$", stripped):
            has_should_panic = False
            fn_idx = idx + 1
            while fn_idx < len(lines) and (
                lines[fn_idx].strip().startswith("#[") or not lines[fn_idx].strip()
            ):
                if "should_panic" in lines[fn_idx]:
                    has_should_panic = True
                fn_idx += 1
            if fn_idx < len(lines) and re.search(r"\bfn\s+([a-zA-Z0-9_]+)\s*\(", lines[fn_idx]):
                fn_name = re.search(r"\bfn\s+([a-zA-Z0-9_]+)\s*\(", lines[fn_idx]).group(1)  # type: ignore[union-attr]
                end_idx = _find_matching_brace_line(lines, fn_idx)
                body = "\n".join(lines[fn_idx : end_idx + 1])
                body_no_comments = re.sub(r"//.*", "", body)
                has_check = has_should_panic or bool(
                    re.search(
                        r"\b(?:assert|assert_eq|assert_ne|debug_assert|debug_assert_eq|debug_assert_ne)\s*!"
                        r"|\.expect\s*\("
                        r"|\bpanic!\s*\("
                        r"|\bverify_[a-zA-Z0-9_]+\s*\(",
                        body_no_comments,
                    )
                )
                if not has_check:
                    violations.append(
                        {
                            "rule": "no_empty_tests",
                            "file": rel_path,
                            "line": fn_idx + 1,
                            "message": f"Test function `{fn_name}` contains no assertion or verification check.",
                        }
                    )
                idx = end_idx + 1
                continue
        idx += 1

    return violations


def scan_anticheat(
    repo_root: Path,
    targets: Sequence[str] = ("crates/ui_gpui", "crates/ui_conformance"),
) -> Dict[str, Any]:
    violations: List[Dict[str, Any]] = []
    scanned_files = 0
    missing_targets: List[str] = []

    for rel_target in targets:
        target_dir = repo_root / rel_target
        if not target_dir.exists():
            missing_targets.append(rel_target)
            continue
        is_conformance = rel_target.rstrip("/") == "crates/ui_conformance"
        rs_files = [target_dir] if target_dir.is_file() else sorted(target_dir.rglob("*.rs"))
        for rs_file in rs_files:
            if any(part in ast_index.IGNORED_DIRS for part in rs_file.parts):
                continue
            rel = str(rs_file.relative_to(repo_root)).replace("\\", "/")
            src = rs_file.read_text(encoding="utf-8", errors="replace")
            scanned_files += 1
            violations.extend(
                scan_rust_file_anticheat(
                    rel,
                    src,
                    check_production_rules=not is_conformance,
                )
            )

    return {
        "passed": len(violations) == 0,
        "scanned_files": scanned_files,
        "missing_targets": missing_targets,
        "violations": violations,
    }


# ---------------------------------------------------------------------------
# Stage Verification & Test Output Parser
# ---------------------------------------------------------------------------


def parse_cargo_test_summary(output: str) -> Dict[str, int]:
    passed = 0
    failed = 0
    ignored = 0
    suites = 0
    for _status, p, f, ig in TEST_RESULT_RE.findall(output):
        suites += 1
        passed += int(p)
        failed += int(f)
        ignored += int(ig)
    return {
        "suites": suites,
        "passed": passed,
        "failed": failed,
        "ignored": ignored,
    }


def compute_error_signature(errors: Sequence[str]) -> str:
    canonical = "\n".join(sorted(e.strip() for e in errors if e.strip()))
    return hashlib.sha256(canonical.encode("utf-8")).hexdigest()[:16]


def _present_gpui_packages(repo_root: Path) -> List[str]:
    candidates = [
        ("crates/ui_core", "uwu-ui-core"),
        ("crates/ui_gpui", "uwu-ui-gpui"),
        ("crates/ui_conformance", "uwu-ui-conformance"),
    ]
    present: List[str] = []
    for rel_dir, pkg in candidates:
        if (repo_root / rel_dir / "Cargo.toml").is_file():
            present.append(pkg)
    return present


def verify_stage(
    repo_root: Path,
    stage_id: int,
    run_tests: bool = False,
    red_check: bool = False,
    allow_incomplete_parity: bool = False,
) -> Dict[str, Any]:
    errors: List[str] = []
    warnings: List[str] = []

    progress = load_json_file(repo_root / PROGRESS_FILE_REL)
    if not progress:
        errors.append(f"Missing or invalid {PROGRESS_FILE_REL}")
        return {
            "passed": False,
            "stage": stage_id,
            "errors": errors,
            "warnings": warnings,
            "error_signature": compute_error_signature(errors),
        }

    stages = progress.get("stages") or []
    stage_obj = next((s for s in stages if isinstance(s, dict) and s.get("id") == stage_id), None)
    if not stage_obj:
        errors.append(f"Stage {stage_id} not found in {PROGRESS_FILE_REL}")
        return {
            "passed": False,
            "stage": stage_id,
            "errors": errors,
            "warnings": warnings,
            "error_signature": compute_error_signature(errors),
        }

    # 1. Manifest drift check
    missing_ids, stale_ids = check_manifest_drift(repo_root)
    if missing_ids:
        errors.append(
            f"parity_manifest.json is missing {len(missing_ids)} item(s) from egui oracle: "
            + ", ".join(missing_ids[:8])
        )
    if stale_ids:
        warnings.append(
            f"parity_manifest.json has {len(stale_ids)} stale item(s): " + ", ".join(stale_ids[:8])
        )

    # 2. Parity items status for this stage
    manifest = load_json_file(repo_root / MANIFEST_FILE_REL) or {}
    stage_items = [
        it
        for it in (manifest.get("items") or [])
        if isinstance(it, dict) and it.get("stage") == stage_id
    ]
    todo_items = [it["id"] for it in stage_items if it.get("status") == "todo"]
    impl_items = [it["id"] for it in stage_items if it.get("status") == "implemented"]
    verified_items = [it["id"] for it in stage_items if it.get("status") == "verified"]

    if not red_check and not allow_incomplete_parity and todo_items:
        errors.append(
            f"Stage {stage_id} still has {len(todo_items)} unimplemented parity item(s): "
            + ", ".join(todo_items[:10])
        )

    # 3. Anti-cheat static scan
    anticheat = scan_anticheat(repo_root)
    for v in anticheat["violations"]:
        errors.append(f"[anticheat:{v['rule']}] {v['file']}:{v['line']} — {v['message']}")

    # 4. 5-Tier DAG check
    try:
        dag_errors, _ = verify_arch_and_conv.check_dag(repo_root)
        for de in dag_errors:
            errors.append(f"[dag] {de}")
    except Exception as exc:
        errors.append(f"[dag] failed to evaluate cargo metadata: {exc}")

    # 5. Optional cargo test execution
    test_summary: Optional[Dict[str, Any]] = None
    if run_tests or red_check:
        pkgs = _present_gpui_packages(repo_root)
        if not pkgs:
            msg = "No GPUI crates (crates/ui_core, crates/ui_gpui, crates/ui_conformance) exist yet."
            if red_check:
                errors.append(f"[red-check] {msg}")
            else:
                warnings.append(msg)
        else:
            cmd = ["cargo", "test"]
            for p in pkgs:
                cmd.extend(["-p", p])
            proc = subprocess.run(
                cmd,
                cwd=repo_root,
                capture_output=True,
                text=True,
                check=False,
            )
            combined = (proc.stdout or "") + "\n" + (proc.stderr or "")
            counts = parse_cargo_test_summary(combined)
            failing_lines = [
                ln.strip()
                for ln in combined.splitlines()
                if "FAILED" in ln or ln.strip().startswith("error") or "panicked at" in ln
            ][:25]
            test_summary = {
                "command": " ".join(cmd),
                "returncode": proc.returncode,
                **counts,
                "failing_lines": failing_lines,
            }
            if red_check:
                if proc.returncode == 0 or counts["failed"] == 0:
                    errors.append(
                        "[red-check] Expected Stage tests to FAIL before implementation, "
                        f"but got returncode={proc.returncode}, failed={counts['failed']}."
                    )
            else:
                min_tests = int(stage_obj.get("min_executed_tests") or 0)
                if proc.returncode != 0 or counts["failed"] > 0:
                    errors.append(
                        f"[tests] cargo test failed (rc={proc.returncode}, failed={counts['failed']})"
                    )
                if counts["ignored"] > 0:
                    errors.append(
                        f"[tests] {counts['ignored']} ignored test(s) detected; ignored tests are forbidden."
                    )
                if counts["passed"] < min_tests:
                    errors.append(
                        f"[tests] Executed passed tests ({counts['passed']}) < Stage {stage_id} floor ({min_tests})."
                    )

    return {
        "passed": len(errors) == 0,
        "stage": stage_id,
        "stage_name": stage_obj.get("name"),
        "seal": load_seal_state(repo_root),
        "parity_summary": {
            "total": len(stage_items),
            "todo": len(todo_items),
            "implemented": len(impl_items),
            "verified": len(verified_items),
        },
        "anticheat": anticheat,
        "test_summary": test_summary,
        "errors": errors,
        "warnings": warnings,
        "error_signature": compute_error_signature(errors),
    }


# ---------------------------------------------------------------------------
# Status & Seal Commands
# ---------------------------------------------------------------------------


def build_status_report(repo_root: Path) -> Dict[str, Any]:
    progress = load_json_file(repo_root / PROGRESS_FILE_REL) or {}
    manifest = load_json_file(repo_root / MANIFEST_FILE_REL) or {}
    items = manifest.get("items") or []

    stage_stats: List[Dict[str, Any]] = []
    for st in progress.get("stages") or []:
        sid = st.get("id")
        st_items = [it for it in items if isinstance(it, dict) and it.get("stage") == sid]
        total = len(st_items)
        done = sum(1 for it in st_items if it.get("status") in ("implemented", "verified"))
        verified = sum(1 for it in st_items if it.get("status") == "verified")
        stage_stats.append(
            {
                "id": sid,
                "name": st.get("name"),
                "status": st.get("status"),
                "parity_total": total,
                "parity_done": done,
                "parity_verified": verified,
                "min_executed_tests": st.get("min_executed_tests", 0),
                "gates": st.get("gates", {}),
            }
        )

    total_all = len(items)
    done_all = sum(
        1 for it in items if isinstance(it, dict) and it.get("status") in ("implemented", "verified")
    )
    verified_all = sum(1 for it in items if isinstance(it, dict) and it.get("status") == "verified")

    return {
        "ui_strategy": progress.get("ui_strategy", "pure-gpui"),
        "current_stage": progress.get("current_stage", 0),
        "seal": load_seal_state(repo_root),
        "parity_overall": {
            "total": total_all,
            "done": done_all,
            "verified": verified_all,
            "percent_done": round((done_all / total_all) * 100.0, 1) if total_all else 0.0,
            "percent_verified": round((verified_all / total_all) * 100.0, 1) if total_all else 0.0,
        },
        "stages": stage_stats,
    }


def set_seal_state(
    repo_root: Path,
    sealed: bool,
    stage_id: Optional[int] = None,
    owner_pane_key: Optional[str] = None,
) -> Dict[str, Any]:
    progress_path = repo_root / PROGRESS_FILE_REL
    progress = load_json_file(progress_path)
    if not progress:
        raise RuntimeError(f"Missing or invalid {PROGRESS_FILE_REL}")

    seal = progress.setdefault("seal", {})
    seal["sealed"] = sealed
    seal["sealed_stage"] = stage_id if sealed else None
    seal["sealed_at"] = (
        dt.datetime.now(dt.timezone.utc).replace(microsecond=0).isoformat() if sealed else None
    )
    seal["owner_pane_key"] = owner_pane_key if sealed else None
    if not isinstance(seal.get("sealed_paths"), list) or not seal["sealed_paths"]:
        seal["sealed_paths"] = list(DEFAULT_SEALED_PATHS)

    progress_path.write_text(json.dumps(progress, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return seal


# ---------------------------------------------------------------------------
# CLI Entrypoint
# ---------------------------------------------------------------------------


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="uwulog-rust GPUI migration verification harness")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_status = sub.add_parser("status", help="Show migration stage & parity status")
    p_status.add_argument("--json", action="store_true")

    p_manifest = sub.add_parser("generate-manifest", help="Generate or check parity_manifest.json")
    p_manifest.add_argument("--write", action="store_true", help="Write parity_manifest.json")
    p_manifest.add_argument("--check-drift", action="store_true", help="Fail if manifest drifts from egui oracle")
    p_manifest.add_argument("--json", action="store_true")

    p_scan = sub.add_parser("scan-anticheat", help="Run AST/token anti-cheat scan on GPUI crates")
    p_scan.add_argument("--target", action="append", default=None, help="Target dir/file relative to repo root")
    p_scan.add_argument("--json", action="store_true")

    p_verify = sub.add_parser("verify-stage", help="Run full external verification gate for Stage N")
    p_verify.add_argument("stage", type=int)
    p_verify.add_argument("--run-tests", action="store_true")
    p_verify.add_argument("--red-check", action="store_true")
    p_verify.add_argument("--allow-incomplete-parity", action="store_true")
    p_verify.add_argument("--json", action="store_true")

    p_seal = sub.add_parser("seal", help="Lock sealed oracle/conformance/egui paths for Stage N")
    p_seal.add_argument("--stage", type=int, required=True)
    p_seal.add_argument(
        "--coordinator-pane",
        action="store_true",
        help="Bind Seal Lock to current ORCA_PANE_KEY so Coordinator can advance stages while workers stay sealed",
    )

    sub.add_parser("unseal", help="Unlock sealed paths (human-only; blocked for AI)")

    args = parser.parse_args(argv)
    repo_root = ast_index.find_repo_root(Path.cwd())

    if args.cmd == "status":
        report = build_status_report(repo_root)
        if args.json:
            print(json.dumps(report, indent=2, ensure_ascii=False))
        else:
            seal = report["seal"]
            overall = report["parity_overall"]
            seal_txt = f"SEALED (stage {seal['sealed_stage']})" if seal["sealed"] else "UNSEALED"
            print(f"uwulog-rust GPUI Migration Status | strategy={report['ui_strategy']} | current_stage={report['current_stage']} | lock={seal_txt}")
            print(
                f"Overall Parity: {overall['verified']}/{overall['total']} verified "
                f"({overall['percent_verified']}%), {overall['done']}/{overall['total']} implemented ({overall['percent_done']}%)"
            )
            print("-" * 88)
            print(f"{'Stage':<7} {'Status':<14} {'Parity':<16} {'MinTests':<9} Name")
            for st in report["stages"]:
                p_str = f"{st['parity_verified']}/{st['parity_done']}/{st['parity_total']}"
                print(
                    f"Stage {st['id']:<1} {str(st['status']):<14} {p_str:<16} "
                    f"{str(st['min_executed_tests']):<9} {st['name']}"
                )
        return 0

    if args.cmd == "generate-manifest":
        if args.check_drift:
            missing, stale = check_manifest_drift(repo_root)
            ok = not missing and not stale
            payload = {"ok": ok, "missing": missing, "stale": stale}
            if args.json:
                print(json.dumps(payload, indent=2, ensure_ascii=False))
            else:
                if ok:
                    print("[migration] parity_manifest.json is 100% synchronized with egui oracle.")
                else:
                    if missing:
                        print(f"[migration] Missing {len(missing)} item(s): {', '.join(missing[:12])}")
                    if stale:
                        print(f"[migration] Stale {len(stale)} item(s): {', '.join(stale[:12])}")
            return 0 if ok else 1

        manifest_path = repo_root / MANIFEST_FILE_REL
        existing = load_json_file(manifest_path)
        doc = build_manifest_document(repo_root, existing)
        if args.write:
            manifest_path.parent.mkdir(parents=True, exist_ok=True)
            manifest_path.write_text(
                json.dumps(doc, indent=2, ensure_ascii=False) + "\n",
                encoding="utf-8",
            )
        if args.json:
            print(json.dumps(doc, indent=2, ensure_ascii=False))
        else:
            action = "Wrote" if args.write else "Previewed"
            print(
                f"[migration] {action} {MANIFEST_FILE_REL}: {doc['total_items']} total parity items "
                f"| categories={doc['counts_by_category']}"
            )
        return 0

    if args.cmd == "scan-anticheat":
        targets = tuple(args.target) if args.target else ("crates/ui_gpui", "crates/ui_conformance")
        res = scan_anticheat(repo_root, targets=targets)
        if args.json:
            print(json.dumps(res, indent=2, ensure_ascii=False))
        else:
            if res["passed"]:
                print(
                    f"[anticheat] PASSED ({res['scanned_files']} file(s) scanned; "
                    f"missing_targets={res['missing_targets']})"
                )
            else:
                print(f"[anticheat] FAILED with {len(res['violations'])} violation(s):")
                for v in res["violations"]:
                    print(f"  - [{v['rule']}] {v['file']}:{v['line']}: {v['message']}")
        return 0 if res["passed"] else 1

    if args.cmd == "verify-stage":
        res = verify_stage(
            repo_root,
            stage_id=args.stage,
            run_tests=args.run_tests,
            red_check=args.red_check,
            allow_incomplete_parity=args.allow_incomplete_parity,
        )
        if args.json:
            print(json.dumps(res, indent=2, ensure_ascii=False))
        else:
            tag = "PASSED" if res["passed"] else "FAILED"
            print(
                f"[verify-stage {args.stage}] {tag} | parity={res['parity_summary']} "
                f"| sig={res['error_signature']}"
            )
            for w in res["warnings"]:
                print(f"  WARN: {w}")
            for e in res["errors"]:
                print(f"  ERROR: {e}")
        return 0 if res["passed"] else 1

    if args.cmd == "seal":
        owner_key = (os.environ.get("ORCA_PANE_KEY") or "").strip() if args.coordinator_pane else None
        owner_key = owner_key or None
        seal = set_seal_state(repo_root, sealed=True, stage_id=args.stage, owner_pane_key=owner_key)
        scope = f"workers-only (owner={owner_key[:12]}...)" if owner_key else "strict-all"
        print(f"[migration] Seal Lock ENABLED ({scope}) for Stage {seal['sealed_stage']} at {seal['sealed_at']}")
        return 0

    if args.cmd == "unseal":
        set_seal_state(repo_root, sealed=False, stage_id=None)
        print("[migration] Seal Lock DISABLED.")
        return 0

    return 1


if __name__ == "__main__":
    sys.exit(main())
