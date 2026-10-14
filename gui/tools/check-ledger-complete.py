#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""台账完整性检查：老架构 75 条入站命令是否**逐条**在台账里出现（A.16 新增）。

分母 = `src/bridge.rs` 的 `enum Inbound` 变体（独立于 coverage-bridge.py 的
parse_inbound 臂名口径——两法互校，A.16 用它裁决了目标文本里的「76」）。
台账漏写某条命令 = 「逐一给出结论」不成立，故做成可重复的机械检查。
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GUI = os.path.dirname(HERE)
ROOT = os.path.dirname(GUI)
BRIDGE = os.path.join(ROOT, "src", "bridge.rs")
LEDGER = os.path.join(ROOT, "docs", "superpowers", "specs", "2026-10-14-gui-poc-parity-ledger.md")
EXPECT = 75


def enum_variants():
    lines = open(BRIDGE, encoding="utf-8").read().splitlines()
    try:
        start = next(i for i, l in enumerate(lines) if re.match(r"pub enum Inbound\b", l))
    except StopIteration:
        return []
    got = []
    for l in lines[start + 1:]:
        if re.match(r"^\}", l):
            break
        m = re.match(r"^\s{4}([A-Z][A-Za-z0-9]*)", l)
        if m and m.group(1) not in got:
            got.append(m.group(1))
    return [v[0].lower() + v[1:] for v in got]


def main():
    cmds = enum_variants()
    print(f"== 台账完整性（命令面）==\n老架构入站命令（enum Inbound 变体）: {len(cmds)}")
    if len(cmds) != EXPECT:
        print(f"  ⚠ 与台账分母 {EXPECT} 不一致：先核对提取口径")
    text = open(LEDGER, encoding="utf-8").read()
    missing = [c for c in cmds if not re.search(r"`" + re.escape(c) + r"`", text)]
    print(f"台账中已提及: {len(cmds) - len(missing)} / {len(cmds)}")
    if missing:
        print(f"  ✗ 未提及（{len(missing)} 条，逐一结论缺失）:")
        for c in missing:
            print(f"     - {c}")
    else:
        print("  ✓ 75 条命令全部在台账中逐一出现")
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
