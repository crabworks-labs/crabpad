#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Compatibility entry; the external CLI behavior oracle lives in backend/tools/."""
import os
import runpy
import sys

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if __name__ == "__main__":
    runpy.run_path(os.path.join(ROOT, "backend", "tools", "check-coverage-tools.py"), run_name="__main__")
