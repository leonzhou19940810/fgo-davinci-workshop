import sys
from pathlib import Path

import pytest


def unit():
    paths = sorted(str(path) for path in Path("tests").glob("test_cv*.py"))
    sys.exit(pytest.main(["-v", *paths]))


def integration():
    sys.exit(pytest.main(["-v", "tests/test_integration.py"]))
