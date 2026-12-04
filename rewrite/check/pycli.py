#!/usr/bin/env python3
"""The Python tools behind the --cli interface: `pycli.py <tool> <argv...>` runs tools/<tool>.py (the lead's
test of a recorded suite's command-line cases)."""
import runpy, sys
from pathlib import Path

tools = Path(__file__).resolve().parents[2] / "tools"
sys.path.insert(0, str(tools))
tool = sys.argv[1]
sys.argv = [str(tools / f"{tool}.py")] + sys.argv[2:]
runpy.run_path(sys.argv[0], run_name="__main__")
