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

# 同 coverage-bridge.py：GBK 控制台打印 ✓/✗/⚠ 会 UnicodeEncodeError（A.23 一并修）。
if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

HERE = os.path.dirname(os.path.abspath(__file__))
# 融合后（2026-10-19）本工具就在仓库根的 tools/ 下：仓库根 = HERE 的上一级。
ROOT = os.path.dirname(HERE)
# 旧宿主 src/bridge.rs 已归档到仓库外（Git HEAD 可恢复）；可用第 1 个参数
# 指向归档目录，缺省时本检查降级为「跳过」而不是整工具崩掉。
#
# A.27 同族修正（与 coverage-reach.py 三态口径一致）：“老参数不可用”不能一律
# 说成「已归档到仓库外」（那是**未提供归档目录**时的仓库事实）。三态：
#   degraded：未提供参数 + 工作树无文件   ⇒ 跳过，exit=0（已明示「本次未校验」）
#   broken  ：文件存在但解析不出命令 ⇒ 非零退出（口径漂移，不得当降级）
#   typo    ：显式提供了归档目录但不可用 ⇒ 非零退出（路径打错）
LEGACY_ROOT = sys.argv[1].strip() if len(sys.argv) > 1 and sys.argv[1].strip() else None
EXPLICIT_ROOT = LEGACY_ROOT is not None
BRIDGE = os.path.join(LEGACY_ROOT, "src", "bridge.rs") if LEGACY_ROOT else None
LEDGER = os.path.join(ROOT, "docs", "superpowers", "specs", "2026-10-14-gui-poc-parity-ledger.md")
EXPECT = 75
# 读归档失败的原因（目录 / 权限 / 设备错误）。空串 = 没读失败。
# 与「文件不存在」是两回事：前者是路径指错了对象或不可读，必须归因到 broken。
READ_ERROR = ""


def enum_variants():
    if not BRIDGE or not os.path.exists(BRIDGE):
        return []
    # A.27 同族：归档候选是「用户随手指的外部路径」，严格 utf-8 解码遇二进制会抛
    # UnicodeDecodeError－－那是解释器栈而非「解析不出命令」的归因，故 lenient 解码。
    # A.28：`os.path.exists()` 对**目录**也返回 True，此时 open() 抛 PermissionError
    # （Windows）——同样是一条解释器栈，读者拿不到「你指的这份归档不可读」的归因。
    # 读失败 != 文件不存在：记录下来让 main() 走 broken 归因分支并说明原因。
    global READ_ERROR
    try:
        with open(BRIDGE, encoding="utf-8", errors="replace") as f:
            lines = f.read().splitlines()
    except OSError as exc:
        READ_ERROR = f"{type(exc).__name__}: {exc.strerror or exc}"
        return []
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
    if not cmds:
        exists = bool(BRIDGE) and os.path.exists(BRIDGE)
        if exists:
            # broken：文件在、取不到命令 = 口径漂移，不得当降级放行。
            print(f"✗ 旧宿主 {BRIDGE} 存在，但从中提取不到 `enum Inbound` 变体：")
            if READ_ERROR:
                print(f"  读取失败：{READ_ERROR}")
                print("  这多半不是旧宿主 bridge.rs（例如给的是目录名或空文件），"
                      "也可能是权限/设备问题。")
            print("  这不是降级态而是缺陷——要么该文件不是旧宿主 bridge.rs，"
                  "要么变体提取口径已失效。")
            print("  请核对文件来源后重跑；本次结果不可引用。")
            return 1
        if EXPLICIT_ROOT:
            # typo：用户显式指定了归档目录却不可用 = 路径打错，
            # 不能套用「已归档到仓库外」那句仓库事实（A.27 三态）。
            print(f"✗ 你显式指定的归档目录不可用：{BRIDGE}")
            print("  期望它含 `src/bridge.rs`。这不是「已归档到仓库外」的降级态"
                  "（那是未提供参数时的仓库事实），而是本次传入的路径有误。")
            print("  请核对参数后重跑；本次结果不可引用。")
            return 1
        # 降级态必须自曝（A.26 同族口径）：exit=0 只代表「本工具没跑成」，不代表
        # 「台账 75 条已逐条核对过」。首版文案只说「跳过」，读的人容易把绿灯当结论。
        print(
            "跳过：找不到旧宿主 src/bridge.rs"
            f"（{BRIDGE or '未提供归档目录'}）；融合后该文件已归档到仓库外，"
            "Git HEAD 可恢复。需要逐条核对时把归档目录作为第 1 个参数传入，例如：\n"
            "  git show HEAD:src/bridge.rs > <归档目录>/src/bridge.rs\n"
            "  python tools/check-ledger-complete.py <归档目录>"
        )
        print("⚠ **本次未做任何台账完整性校验**（exit=0 仅表示本工具正常退出，"
              "不得当作「75 条已逐条核对」的结论引用）")
        return 0
    print(f"== 台账完整性（命令面）==\n老架构入站命令（enum Inbound 变体）: {len(cmds)}")
    if len(cmds) != EXPECT:
        print(f"  ⚠ 与台账分母 {EXPECT} 不一致：先核对提取口径")
    with open(LEDGER, encoding="utf-8", errors="replace") as f:
        text = f.read()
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
