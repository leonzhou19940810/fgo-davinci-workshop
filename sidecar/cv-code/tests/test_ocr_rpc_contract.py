"""Cross-language guard for handlers that use the shared OCR worker."""
import ast
import re
from pathlib import Path


def test_ocr_reachable_handlers_share_worker_and_transport_budgets():
    root = Path(__file__).resolve().parents[3]
    package = root / "sidecar/cv-code/mash_cv"
    functions = {}
    handlers = {}
    for path in package.glob("*.py"):
        for node in ast.parse(path.read_text(encoding="utf8")).body:
            if not isinstance(node, ast.FunctionDef):
                continue
            functions.setdefault(node.name, []).append(node)
            if path.name == "cv.py" and node.name in ("_dispatch_command_inner", "_handle_grid_command"):
                for statement in node.body:
                    if isinstance(statement, ast.Assign) and isinstance(statement.value, ast.Dict):
                        table = statement.value
                        handlers.update((k.value, v) for k, v in zip(table.keys, table.values))

    # Include callbacks passed by name as well as module-qualified calls.
    def refs(node):
        return {n.id if isinstance(n, ast.Name) else n.attr for n in ast.walk(node)
                if isinstance(n, (ast.Name, ast.Attribute))}

    reachable = {"_ocr_region", "_get_ocr"}
    edges = {name: set.union(*(refs(node) for node in nodes)) for name, nodes in functions.items()}
    while more := {name for name, deps in edges.items() if deps & reachable} - reachable:
        reachable.update(more)
    commands = {name for name, handler in handlers.items() if refs(handler) & reachable}
    assert {"find_element_by_name", "read_bond_level_up", "read_ember_stock", "read_storm_stock",
            "read_craft_essence_grid", "read_craft_essence_main_target", "find_supports",
            "ocr_region", "read_cn_story_list"} <= commands
    from mash_cv.ocr_client import OCR_WORKER_TOTAL_BUDGET_SECONDS
    assert OCR_WORKER_TOTAL_BUDGET_SECONDS == 50.0
    wrapper = functions["_dispatch_command"][0]
    assert any(isinstance(s, ast.With) and "ocr_command_budget" in refs(s.items[0].context_expr)
               and "_dispatch_command_inner" in refs(s) for s in wrapper.body)

    screen = root / "src-tauri/src/screen"
    sources = [screen / "operations.rs", screen / "client.rs", *screen.glob("operations/*.rs")]
    code = "\n".join(p.read_text(encoding="utf8").split("#[cfg(test)]\nmod ")[0] for p in sources)
    assert "RECOVERABLE_OCR_COMMAND_TIMEOUT: Duration = Duration::from_secs(60)" in code
    methods = re.split(r"\bfn\s+\w+\s*\(", code)
    for command in sorted(commands):
        variant = "".join(word.capitalize() for word in command.split("_"))
        callers = [m for m in methods if f"SidecarCommand::{variant}," in m]
        assert callers and all(re.search(
            r"send_recv_with_timeout\(\s*&req,\s*RECOVERABLE_OCR_COMMAND_TIMEOUT,?\s*\)", m
        ) and not re.search(r"\.send_recv\(", m) for m in callers), command
