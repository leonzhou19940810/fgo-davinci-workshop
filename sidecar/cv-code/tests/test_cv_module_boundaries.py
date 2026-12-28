"""Protocol entry points and shared runtime ownership after domain extraction."""

import ast
from importlib.util import resolve_name
import json
import os
from pathlib import Path
import subprocess
import sys
import numpy as np
import pytest
from mash_cv import cv, ocr_client, runtime, support_rows


@pytest.mark.parametrize("entry", ["package", "callable", "runtime-launcher"])
def test_recognition_domains_start_through_supported_entry_points(entry):
    source = Path(__file__).resolve().parents[1]
    if entry == "package":
        arguments = ["-m", "mash_cv"]
    elif entry == "callable":
        arguments = ["-c", "from mash_cv import main; main()"]
    else:
        arguments = [str(source.parent / "cv-runtime" / "runtime_launcher.py")]
    environment = os.environ.copy()
    environment["MASH_CV_CODE_DIR"] = str(source)
    requests = [
        {"cmd": "ping", "id": "ping"},
        {"cmd": "set_server", "server": "CN", "id": "server"},
        {"cmd": "release_ocr", "id": "release"},
        {"cmd": "quit"},
    ]
    result = subprocess.run(
        [sys.executable, *arguments],
        input="".join(json.dumps(request) + "\n" for request in requests),
        capture_output=True,
        text=True,
        env=environment,
        timeout=15,
        check=True,
    )
    responses = [json.loads(line) for line in result.stdout.splitlines()]
    assert responses == [
        {"ok": True, "recognitionDiagnosticsVersion": 1, "id": "ping"},
        {"ok": True, "server": "CN", "ocrReset": True, "id": "server"},
        {"ok": True, "released": False, "id": "release"},
    ]


def test_domain_ocr_observes_server_changes_and_shared_worker_release(monkeypatch):
    events = []

    class Worker:
        def __init__(self, server):
            self.server = server
            events.append(("create", server))

        def __call__(self, _crop):
            events.append(("read", self.server))
            level = 90 if self.server == "JP" else 120
            return [[None, f"Lv.{level}/{level}", 0.99]], 0

        def close(self, reason):
            events.append(("close", self.server, reason))

    monkeypatch.setattr(ocr_client, "OcrWorkerClient", Worker)
    monkeypatch.setattr(runtime, "_ocr_engine", None)
    monkeypatch.setattr(runtime, "_current_server", "JP")
    image = np.zeros((1080, 1920, 3), np.uint8)
    row = {"y": 0.3}
    assert support_rows._support_extract_servant_level(image, row) == 90
    assert cv._support_extract_servant_level(image, row) == 90
    assert cv._set_server("CN")["ocrReset"] is True
    assert support_rows._support_extract_servant_level(image, row) == 120
    assert cv._release_ocr() == {"ok": True, "released": True}
    assert runtime._ocr_engine is None
    assert events == [
        ("create", "JP"),
        ("read", "JP"),
        ("read", "JP"),
        ("close", "JP", "server-changed"),
        ("create", "CN"),
        ("read", "CN"),
        ("close", "CN", "released"),
    ]


def test_recognition_modules_do_not_import_the_repl_or_couple_quest_readers():
    package = Path(__file__).resolve().parents[1] / "mash_cv"
    violations = []
    for path in sorted(package.rglob("*.py")):
        relative = path.relative_to(package)
        if relative.as_posix() in {"__init__.py", "cv.py"}:
            continue  # Package API and the REPL itself.
        forbidden = {"cv"}
        if path.stem in {"cn_free_quest", "cn_story_quest", "cn_quest_cost"}:
            forbidden.update({"cn_free_quest", "cn_story_quest"})
        parent = ".".join(("mash_cv", *relative.parent.parts))
        for node in ast.walk(ast.parse(path.read_text(encoding="utf-8"))):
            if isinstance(node, ast.Import):
                targets = [alias.name for alias in node.names]
            elif isinstance(node, ast.ImportFrom):
                module = resolve_name("." * node.level + (node.module or ""), parent)
                targets = [f"{module}.{alias.name}" for alias in node.names]
            else:
                continue
            for target in targets:
                if target.removeprefix("mash_cv.").split(".")[0] in forbidden:
                    violations.append(f"{relative}:{node.lineno} imports {target}")
    assert not violations, "\n".join(violations)
