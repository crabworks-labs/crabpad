#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""桥命令「UI 可达性」机械事实清单（A.15 新增）。

**为什么需要这个**：`coverage-bridge.py` 回答「宿主实现了哪些命令」，
但它回答不了「用户点得到吗」。A.15 踩到的正是这个区别：6 条大文件/图片命令
宿主侧全部实现且过了桥级+真实事件循环实证，但**驱动它们的 Vue 组件在新架构里
是桩**（`gui/stubs/EditorHost.vue` / `gui/stubs/PreviewPane.vue`），或被
「必须存在大文件标签」的前置条件门控 → 当前 UI 上 0/6 可达。

**工具只输出可机械证明的事实**（避免假结论）：
  1. 命令是否在 `appshell.rs::bridge_command` 里有臂（复用 coverage-bridge 的口径）；
  2. 前端 `ui/src` 里该命令的发送函数（`send<Command>` 约定）出现在哪些文件；
  3. 这些文件对应的组件是否有桩替换（`gui/stubs/<Base>.vue` 存在 = 新架构用桩）。

**不做的判断**（留给台账人工写，工具不猜）：前置门控（如「仅大文件标签才发
searchFile」）、事件是否真会到达、渲染是否可见——这些需要读代码 + 冒烟。

用法：python gui/tools/coverage-reach.py
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GUI = os.path.dirname(HERE)
ROOT = os.path.dirname(GUI)
APPSHELL = os.path.join(GUI, "src", "appshell.rs")
UI_SRC = os.path.join(ROOT, "ui", "src")
STUBS = os.path.join(GUI, "stubs")

OLD_BRIDGE = os.path.join(ROOT, "src", "bridge.rs")

# ── 命令提取：**口径照抄** coverage-bridge.py（同一份分母，不另立一套）──────────
# coverage-bridge.py 的注释记录了三次假数（71/36/73）与最终口径：按 `"ready"` 臂的
# 缩进动态探测顶层臂、同缩进行取全部引号名（分组臂 `"a" | "b" =>` 一次收全）。
ARM = re.compile(r'^\s*"([A-Za-z][A-Za-z0-9_]*)"\s*=>')
QUOTED = re.compile(r'"([A-Za-z][A-Za-z0-9_]*)"')
# 台账分母（漂移即告警——本工具不自己另算一个数）
EXPECT_OLD, EXPECT_NEW = 75, 31


def top_arm_names(lines):
    indent = None
    for ln in lines:
        m = re.match(r'^( +)"ready"\s*=>', ln)
        if m:
            indent = len(m.group(1))
            break
    if indent is None:
        return []
    pat = re.compile(
        r'^ {%d}(?:"[A-Za-z][A-Za-z0-9_]*"\s*\|\s*)*"[A-Za-z][A-Za-z0-9_]*"\s*=>' % indent
    )
    got = []
    for ln in lines:
        if pat.match(ln):
            for n in QUOTED.findall(ln):
                if n not in got:
                    got.append(n)
    return got


def region(path, start_pat, stop_pat):
    try:
        lines = open(path, encoding="utf-8").read().splitlines()
    except OSError:
        return []
    out, on = [], False
    for ln in lines:
        if not on:
            if re.search(start_pat, ln):
                on = True
            continue
        if re.search(stop_pat, ln):
            break
        out.append(ln)
    return out


def old_commands():
    return top_arm_names(region(OLD_BRIDGE, r"fn parse_inbound", r"^\s*(pub )?fn "))


def implemented_commands():
    """新架构 bridge_command 的派发臂（区间定位同 coverage-bridge.py：不是 pump_bridge）。"""
    src = open(APPSHELL, encoding="utf-8", errors="replace").read()
    if "fn bridge_command" not in src:
        return []
    return top_arm_names(region(APPSHELL, r"fn bridge_command", r"^\s{0,4}(pub )?fn "))


def send_name(cmd):
    """命令名 → 前端发送函数名（约定 send + PascalCase）。"""
    return "send" + cmd[0].upper() + cmd[1:]


def ui_files_with(text):
    """ui/src 下含该文本的文件（相对 ui/src 的路径）。"""
    hits = []
    pat = re.compile(r"\b" + re.escape(text) + r"\b")
    for base, _dirs, files in os.walk(UI_SRC):
        for fn in files:
            if not fn.endswith((".ts", ".vue")):
                continue
            p = os.path.join(base, fn)
            try:
                with open(p, encoding="utf-8") as f:
                    if pat.search(f.read()):
                        hits.append(os.path.relpath(p, UI_SRC).replace("\\", "/"))
            except OSError:
                continue
    return sorted(hits)


def stub_for(rel):
    """该前端文件是否有新架构桩替换（同名 .vue → gui/stubs/<Name>.vue）。"""
    name = os.path.basename(rel)
    if name.endswith(".vue") and os.path.exists(os.path.join(STUBS, name)):
        return True
    return False


def main():
    impl = implemented_commands()
    cmds = old_commands()
    if not cmds:
        print(f"跳过：找不到老架构权威面 {OLD_BRIDGE}（worktree 里属正常——该文件在主工作区）")
        cmds = sorted(impl)

    print("== 桥命令 UI 可达性（机械事实）==")
    print(f"老架构入站命令: {len(cmds)}   新架构已分派: {len(impl)}")
    # 分母漂移告警：工具不另立一套数，与台账/coverage-bridge.py 对不上就吼出来
    if cmds and len(cmds) != EXPECT_OLD:
        print(f"  ⚠ 老架构分母 {len(cmds)} ≠ 台账 {EXPECT_OLD}：提取口径或台账数字需核对"
              "（口径权威 = coverage-bridge.py）")
    if impl and len(impl) != EXPECT_NEW:
        print(f"  ⚠ 新架构分母 {len(impl)} ≠ 台账 {EXPECT_NEW}：先跑 coverage-bridge.py 核对"
              "，再同步台账与 EXPECT_NEW")
    print()
    print(f"{'命令':<22}{'宿主臂':<8}{'前端发送函数':<20}{'调用文件（桩?）'}")
    print("-" * 96)
    stubbed_total = 0
    reached = 0
    for c in cmds:
        has_arm = c in impl
        fn = send_name(c)
        files = ui_files_with(fn)
        # 只认「函数名」出现在非 client.ts 的文件 = 真调用点（client.ts 是定义处）
        callers = [f for f in files if not f.endswith("bridge/client.ts")]
        if not callers:
            note = "（无调用点）"
        else:
            parts = []
            for f in callers:
                st = stub_for(f)
                if st:
                    stubbed_total += 1
                parts.append(f + ("【桩】" if st else ""))
            note = " ".join(parts)
            if has_arm and not any(stub_for(f) for f in callers):
                reached += 1
        print(f"{c:<22}{'有' if has_arm else '—':<8}{fn:<20}{note}")

    print()
    print("判定提示（工具不代答）：")
    print("  1) 「有臂 + 调用点在非桩文件」仍可能被前置门控挡住（例：FindPanel 只在")
    print("     大文件标签上发 searchFile；而大文件标签需要宿主发 fileLarge）。")
    print("  2) 「调用点在桩文件」= 新架构用桩替换了该组件 → 该路径当前不可达。")
    print(f"  3) 本表统计：调用点落在桩文件上的 (命令,文件) 对 = {stubbed_total}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
