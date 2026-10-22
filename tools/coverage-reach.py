#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""桥命令「UI 可达性」机械事实清单（A.15 新增）。

**为什么需要这个**：`coverage-bridge.py` 回答「宿主实现了哪些命令」，
但它回答不了「用户点得到吗」。A.15 踩到的正是这个区别：6 条大文件/图片命令
宿主侧全部实现且过了桥级+真实事件循环实证，但**驱动它们的 Vue 组件在新架构里
是桩**（`stubs/EditorHost.vue` / `stubs/PreviewPane.vue`），或被
「必须存在大文件标签」的前置条件门控 → 当前 UI 上 0/6 可达。

**工具只输出可机械证明的事实**（避免假结论）：
  1. 命令是否在 `appshell.rs::bridge_command` 里有臂（复用 coverage-bridge 的口径）；
  2. 前端 `ui/src` 里该命令的发送函数（`send<Command>` 约定）出现在哪些文件；
  3. 这些文件对应的组件是否有桩替换（`stubs/<Base>.vue` 存在 = 新架构用桩）。

**不做的判断**（留给台账人工写，工具不猜）：前置门控（如「仅大文件标签才发
searchFile」）、事件是否真会到达、渲染是否可见——这些需要读代码 + 冒烟。

用法：python tools/coverage-reach.py [<旧宿主归档目录|旧 bridge.rs 文件>]
      （缺省时老侧降级为「未校验」；也可用 CRABPAD_OLD_BRIDGE 环境变量）
"""
import os
import re
import sys

# 同 coverage-bridge.py：GBK 控制台（Windows 中文区默认 cp936）打印 ⚠ 会
# UnicodeEncodeError、exit=1——本工具在分母漂移告警分支上必现（A.23 家族漏修，
# A.23 只修了 coverage-bridge.py 与 check-ledger-complete.py）。
if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

HERE = os.path.dirname(os.path.abspath(__file__))
# 融合后（2026-10-19）本工具就在仓库根的 tools/ 下：仓库根 = HERE 的上一级，源码在 <repo>/src。
ROOT = os.path.dirname(HERE)
APPSHELL = os.path.join(ROOT, "src", "appshell.rs")
UI_SRC = os.path.join(ROOT, "ui", "src")
STUBS = os.path.join(ROOT, "stubs")

# ── 老架构权威面定位 ───────────────────────────────────────────────────────────
# 旧宿主 bridge.rs 已归档到仓库外（Git HEAD 可恢复）：缺失时老分母不可校验。
# **必须提供外部指向入口**：否则「恢复老侧校验」的唯一做法是把归档文件拷回工作树
# src/bridge.rs——那会变成可被误提交的未跟踪文件，而工具输出/文档却让人这么干
# （A.26 修：说的恢复路径必须真的可执行，且不污染工作树）。
# 优先级：argv[1] > 环境变量 CRABPAD_OLD_BRIDGE > 工作树缺省路径。
#
# A.27 修两处判据（都是「把不同原因说成同一个」）：
# ① **候选按「含 fn parse_inbound」挑**——归档根目录里 src/bridge.rs 与顶层 bridge.rs
#    可能同时存在（真/假各一），只按存在性取首个会拿到假的那份，然后误报「找不到」。
# ② 调用方必须**区分「文件不存在（降级）」与「文件存在但解析不出命令（口径漂移）」**：
#    后者是可重跑的真实缺陷，不能打印一句「已归档」就降级放行。
def _old_bridge_candidates():
    cand = sys.argv[1] if len(sys.argv) > 1 else os.environ.get("CRABPAD_OLD_BRIDGE", "")
    if not cand:
        return [os.path.join(ROOT, "src", "bridge.rs")]
    # 既接受「bridge.rs 文件本身」，也接受「含 src/bridge.rs 的归档根目录」
    if os.path.isdir(cand):
        return [os.path.join(cand, "src", "bridge.rs"), os.path.join(cand, "bridge.rs")]
    return [cand]


def _has_parse_inbound(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return "fn parse_inbound" in f.read()
    except OSError:
        return False


def _resolve_old_bridge():
    cands = _old_bridge_candidates()
    for p in cands:
        if os.path.exists(p) and _has_parse_inbound(p):
            return p
    for p in cands:
        if os.path.exists(p):
            return p
    return cands[0]


OLD_BRIDGE = _resolve_old_bridge()

# 读取归档时失败的原因（目录 / 权限 / 设备错误）。键 = 路径。
# A.28：与「读到了但没有入站命令臂」同走 broken 态，但必须能把原因说出来——
# 否则「用户给的是个目录」会被归因成「提取口径失效」，导向错误排查方向。
READ_ERRORS = {}

# ── 命令提取：**口径照抄** coverage-bridge.py（同一份分母，不另立一套）──────────
# coverage-bridge.py 的注释记录了假数（71/36）与最终口径：按 `"ready"` 臂的缩进
# 动态探测顶层臂、同缩进行只取 **`=>` 左侧**引号名（分组臂 `"a" | "b" =>` 一次收全；
# 臂体里的字符串载荷不是命令）。
ARM = re.compile(r'^\s*"([A-Za-z][A-Za-z0-9_]*)"\s*=>')
QUOTED = re.compile(r'"([A-Za-z][A-Za-z0-9_]*)"')
# 台账分母（漂移即告警——本工具不自己另算一个数）。
# EXPECT_NEW 曾写 31（口头数），与实测差 42 → 告警分支**每次必走**，GBK 控制台必崩在
# ⚠ 上、工具跑不到输出表格（A.23 家族漏修的另一半）。A.23 补齐会议配置 5 条后同步实测值 74；
# A.24 补齐最后一条 meetingStorageMigrate 后再同步为 75（老/新分母现相等 = 命令面 100%）。
EXPECT_OLD, EXPECT_NEW = 75, 75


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
            # 只取 `=>` 左侧（口径照抄 coverage-bridge.py）：臂体里的字符串载荷不是命令
            head = ln.split("=>", 1)[0]
            for n in QUOTED.findall(head):
                if n not in got:
                    got.append(n)
    return got


def region(path, start_pat, stop_pat):
    # A.27 修：除 OSError 外还必须容 UnicodeDecodeError。归档候选是「用户随手指的路径」，
    # 指到二进制文件（或任何非 UTF-8 文件）时严格解码会抛 traceback——那既不是本工具要报的
    # 「存在但提取不到命令」，也不该把解释器栈糊到读者脸上。统一按 lenient 读，
    # 读不出命令自然走调用方的 broken 分支。
    # A.28：读失败（目录 / 权限 / 设备）与「读到了但没有臂」都归 broken，但前者要能说清
    # 原因——否则「你给的是个目录」会被读成「提取口径失效」，把人支到错误的方向去查。
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            lines = f.read().splitlines()
    except (OSError, ValueError) as exc:
        READ_ERRORS[path] = f"{type(exc).__name__}: {getattr(exc, 'strerror', None) or exc}"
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
    """该前端文件是否有新架构桩替换（同名 .vue → stubs/<Name>.vue）。"""
    name = os.path.basename(rel)
    if name.endswith(".vue") and os.path.exists(os.path.join(STUBS, name)):
        return True
    return False


def _explicit_old_bridge_requested():
    """用户是否**显式**指定了老架构路径（argv[1] 或 CRABPAD_OLD_BRIDGE）。

    A.27 第三处：显式给了路径却不存在时不能报「已归档到仓库外」——那是仓库事实，
    而这里是「你给的路径不存在」（多半是打错）。两者混用会让一次误配置看起来
    像一次正常的降级，且 exit=0。
    """
    if len(sys.argv) > 1 and sys.argv[1].strip():
        return True
    return bool(os.environ.get("CRABPAD_OLD_BRIDGE", "").strip())


def main():
    impl = implemented_commands()
    cmds = old_commands()
    # 三种「老分母为空」原因完全不同，绝不能混成一句「已归档」：
    # ① 文件不存在 且 用户没指定外部路径 → 降级态（仓库事实：融合后归档到仓库外）；
    # ② 文件存在但取不到臂 → **口径漂移/解析失效**，是可重跑的真实缺陷，必须非零退出。
    #    曾把 ② 也当降级放行，于是「文件在、解析器坏了」这种最该吼出来的情况反而静默，
    #    而 cmds 被赋成 sorted(impl) 后表头又显示「老架构入站命令: 75」= 自证自己。
    # ③ 文件不存在 但用户**显式**指定了路径 → 「你给的路径不存在」，不是仓库事实，
    #    也不是可降级情形（否则打错路径会被当成正常降级、exit=0 静默通过）。
    exists = os.path.exists(OLD_BRIDGE)
    explicit = _explicit_old_bridge_requested()
    degraded = not cmds and not exists and not explicit
    broken = not cmds and exists
    typo = not cmds and not exists and explicit
    if typo:
        print(f"✗ 你显式指定的老架构路径不存在：{OLD_BRIDGE}")
        print("  这不是「已归档到仓库外」的降级态（那是未指定路径时的仓库事实），"
              "而是本次传入的路径有误。")
        print("  请核对 argv[1] / CRABPAD_OLD_BRIDGE 指向的是旧宿主 bridge.rs 或含 "
              "src/bridge.rs 的归档根目录后重跑；本次结果不可引用。")
        return 1
    if degraded:
        print(f"跳过：找不到老架构权威面 {OLD_BRIDGE}"
              "（融合后该文件已归档到仓库外，Git HEAD 可恢复；本次以新架构命令面为分母）")
        cmds = sorted(impl)
    elif broken:
        print(f"✗ 老架构权威面 {OLD_BRIDGE} 存在，但从中提取不到任何入站命令：")
        reason = READ_ERRORS.get(OLD_BRIDGE)
        if reason:
            print(f"  读取失败：{reason}")
            print("  这多半不是旧宿主 bridge.rs（例如给的是目录名），"
                  "也可能是权限/设备问题——先核对路径指向的对象。")
        print("  期望在 `fn parse_inbound` 区间内找到顶层命令臂（形如 \"cmdName\" => ...），实得 0 条。")
        print("  这不是降级态而是缺陷——要么该文件不是旧宿主 bridge.rs，要么提取口径"
              "（top_arm_names）已失效。请核对文件来源与口径后重跑，不要引用本次结果。")
        return 1
    print()
    print("== 桥命令 UI 可达性（机械事实）==")
    old_label = f"{len(cmds)}" if not degraded else "不可用（bridge.rs 已归档，未校验）"
    print(f"老架构入站命令: {old_label}   新架构已分派: {len(impl)}")
    # 分母漂移告警：工具不另立一套数，与台账/coverage-bridge.py 对不上就吼出来
    if not degraded and len(cmds) != EXPECT_OLD:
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
    if degraded:
        print("  4) **本次为降级态**：命令清单取自新架构 bridge_command，故「宿主臂」一列")
        print("     全为「有」属定义使然、不含信息；老架构分母与 EXPECT_OLD 比对已跳过。")
        print("     要恢复老侧校验（不必把归档文件拷回工作树）：")
        print("       git show HEAD:src/bridge.rs > <归档目录>/src/bridge.rs")
        print("       python tools/coverage-reach.py <归档目录>      # 或 bridge.rs 文件本身")
        print("       # 也可用环境变量：CRABPAD_OLD_BRIDGE=<归档目录|文件>")
    return 0


if __name__ == "__main__":
    sys.exit(main())
