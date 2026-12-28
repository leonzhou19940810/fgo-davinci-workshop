"""Cross-language guard for handlers that use the shared OCR worker."""
import ast
import re
from pathlib import Path

import pytest

from mash_cv import runtime


@pytest.mark.parametrize("action,options", [
    ("read_cn_free_quest", {"titleRegion": {"y": .2, "h": .03}}),
    ("read_cn_story_list", {}),
    ("ocr_region", {}),  # digit reread and ordinary firewall
    ("ocr_region", {"minScore": 0.0}),  # resource dialog
    ("ocr_region", {"completeActivityTitles": True}),
])
def test_safety_timeout_recycles_without_reusing_stale_frame(monkeypatch, action, options):
    from types import SimpleNamespace
    import numpy as np
    from mash_cv import cv, ocr_client

    attempts, closed = [], []

    class Worker:
        def __init__(self, generation):
            self.generation = generation
            self.process = SimpleNamespace(pid=generation)

        def request(self, header, parts, timeout, *, deadline):
            if header["action"] != "ping":
                attempts.append(self.generation)
                if self.generation == 1:
                    raise TimeoutError("OCR worker did not answer within 22s")
            return {"ok": True, "result": []}

        def close(self, *, deadline):
            closed.append(self.generation)

    frame = np.zeros((1080, 1920, 3), np.uint8)
    frame[:, 1200:1220] = 255
    client = ocr_client.OcrWorkerClient("CN", idle_timeout_seconds=0)
    monkeypatch.setattr(ocr_client, "_WorkerProcess", Worker)
    monkeypatch.setattr(cv, "_load_frame", lambda _: (frame, None))
    monkeypatch.setattr(runtime, "_get_ocr", lambda: client)
    with pytest.raises(TimeoutError, match="within 22s"):
        cv._dispatch_command(action, options)
    assert attempts == closed == [1]
    # A separate command can read a new frame.
    assert client(frame)[0] == []
    client.close()


def test_chapter_map_timeout_does_not_return_empty_success_or_relax_cost_checks(monkeypatch):
    import numpy as np
    from mash_cv import cv
    from mash_cv.ocr_client import OcrWorkerClient

    frame = np.zeros((130, 1018, 3), np.uint8)
    frame[0, 0] = 1
    client = OcrWorkerClient("CN", idle_timeout_seconds=0)
    calls = []

    def fail(action, images, **options):
        calls.append((action, options["chapter_map"], options["text_score"]))
        raise RuntimeError("OCR worker failed after retry: OCR worker did not answer within 22s")

    monkeypatch.setattr(client, "_request", fail)
    monkeypatch.setattr(cv, "_load_frame", lambda _: (frame, None))
    monkeypatch.setattr(runtime, "_get_ocr", lambda: client)
    for options in ({"chapterMap": True}, {}, {"minScore": 0.0}, {"completeActivityTitles": True}):
        with pytest.raises(RuntimeError, match="OCR worker did not answer"):
            cv._dispatch_command("ocr_region", options)
    assert calls == [("detect", True, None), ("detect", False, None),
                     ("detect", False, 0.0), ("detect", False, None)]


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
        if command == "find_enhancement_servant_grid":
            # Only the cn_bond branch invokes OCR. Verify the early return,
            # the ordinary path's call graph and *both* transport contracts.
            grid, = functions["_find_enhancement_servant_grid"]
            branch, = [n for n in grid.body if isinstance(n, ast.If)
                       and ast.unparse(n.test) == "cmd.get('layout') == 'cn_bond'"]
            assert isinstance(branch.body[-1], ast.Return) and not branch.orelse
            assert refs(branch) & reachable
            assert not any(refs(n) & reachable for n in grid.body if n is not branch)
            ordinary, = [m for m in callers if '"anchorTemplateKey"' in m and '"layout"' not in m]
            assert "self.send_recv(&req)?" in ordinary and "send_recv_with_timeout" not in ordinary
            callers = [m for m in callers if m != ordinary]
            assert len(callers) == 1 and re.search(r'"layout"\s*:\s*"cn_bond"', callers[0])
        assert callers and all(re.search(
            r"send_recv_with_timeout\(\s*&req,\s*RECOVERABLE_OCR_COMMAND_TIMEOUT,?\s*\)", m
        ) and not re.search(r"\.send_recv\(", m) for m in callers), command
