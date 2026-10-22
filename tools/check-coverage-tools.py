#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""台账 §0「复现口径」静态锁：引用可解析 + 工具能安全打印。

**为什么锁这个**：§0 是整份台账的地基——「每一项的判定都能用下面三条命令之一
重放」。但这份口径自身先后失守过三处（同一失效模式：声称可重放、实际不能）：
  1. `coverage-bridge.py` 在 GBK 控制台（Windows 中文区默认 cp936）打印 "✓" 抛
     `UnicodeEncodeError`、exit=1（任一域 100% 覆盖时必现）——A.23 已修；
  2. 同一守卫**没有跟着修到**同族工具：`coverage-reach.py` 仍 exit=1（且它的期望
     分母常量过期，告警分支每次必走，工具根本跑不到输出表格），
     `vue-nativec/coverage-sheet.py` 仍写 GBK 字节（UTF-8 读取方看到乱码）；
  3. §0 写的 `python gui/tools/coverage-sheet.py` **这个路径不存在**（真实路径在
     `vue-nativec/` 下），照抄命令只会拿到 exit=2。

本锁把这三件事收敛成两条可重复断言：
  A. 台账里出现的每个工具路径（命令列 `python <path>.py` 与来源列反引号路径）
     都必须真实存在；
  B. `tools/` 下每个 python 工具都必须带 UTF-8 输出守卫
     `sys.stdout.reconfigure(encoding="utf-8", ...)`：会打印 cp936 编不出字符
     （✓ ⚠ ✗）的工具缺了它，中文控制台下必然 UnicodeEncodeError；只会打印中文的
     工具缺了它，中文在 UTF-8 读取方（管道 / 本会话 harness）显示为乱码——两种都
     让 §0 的「可复现」名不副实（读不出来 = 复现不了）。
  C. `coverage-reach.py` 的**降级态必须自曝**：融合后 `src/bridge.rs` 归档到仓库外，
     老架构分母不可得。首版直接 `cmds = sorted(impl)` 兜底，于是表头「老架构入站
     命令: 75」其实是新架构的数，`EXPECT_OLD` 漂移告警因两侧同源而永不触发——
     工具在用自己的数自证自己（本仓库反复收缴的同型失效）。断言 = 源码里必须
     显式记账降级（`degraded = not cmds`）、漂移比对必须在非降级态才做、且输出
     必须向读者挑明降级态结论不可当老侧校验用。
     同族 `check-ledger-complete.py` 降级时 exit=0 但不校验任何东西，也必须明示
     「本次未做任何台账完整性校验」，否则绿灯会被读成「75 条已逐条核对」。
     并且：**降级态宣称的恢复路径必须真的可执行**——文案叫读者「从 Git HEAD 取回
     `src/bridge.rs` 再跑」，但工具只认工作树死路径（无 argv / 无 env 入口）时，
     唯一做法是把归档文件拷回工作树，那会变成可被误提交的未跟踪文件。故必须存在
     外部指向入口（`sys.argv[1]` / `CRABPAD_OLD_BRIDGE`）。
  D. **字面判据不够，必须行为实证**（C6）：C1–C5c 全是源码字面/结构匹配，实测
     `_resolve_old_bridge()` 里加一行 `return <死路径>` 短路即可让三处字面全在、
     全部断言全绿而入口彻底失效（已实测复现）。故 C6 真起子进程：造临时归档目录
     （只含 `src/bridge.rs`），分别以 argv 与 env 两种入口 import 该模块，读回
     `OLD_BRIDGE` 并断言等于该归档内的文件——这才是「入口真的生效」。
  E. **C6 只证明「路径解析到哪个文件」，不证明「打印的老分母取自那个文件」**
     （A.27 补 C7–C12，全部真跑工具、核对打印数字与退出码）：
       C7  假归档（2 条臂）⇒ 打印的老分母必须是 2（否则分母另有来源 = 自证）；
       C8  归档存在但提取不到命令 ⇒ 必须非零退出并说明「存在但提取不到」，
           不能混成「文件已归档」的降级态 exit=0（实测 V2 变体曾全绿放行）；
       C9  归档内 `src/bridge.rs` 是假文件、顶层 `bridge.rs` 是真的 ⇒ 必须选中
           能解析的那份（只按存在性取首个会拿到假的再误报「找不到」）；
       C10 文件确实缺失（且用户没指定外部路径）⇒ 仍须降级 exit=0 且标「不可用（未校验）」；
       C11 归档是**非 UTF-8 二进制** ⇒ 必须走 broken 分支的非零退出并给出归因，
           不能抛 `UnicodeDecodeError` traceback（`region()` 严格解码曾如此：
           退出码对但归因信息全丢，现场看起来像工具自己坏了）。
       C12 **显式指定**了路径（argv/env）但该路径不可用 ⇒ 必须非零退出，且不得套用
           「已归档到仓库外」那句仓库事实（实测旧实现：显式传一个不存在的路径 ⇒
           exit=0 + 「跳过：找不到老架构权威面…已归档到仓库外」，一次误配置看起来
           像一次正常降级）。
  F. **同一失效模式会顺着「同族工具」继续传**（C13）：`check-ledger-complete.py`
     也是「显式给路径」的工具，A.27 实测它对显式传入的不存在目录同样输出「已归档
     到仓库外」并 exit=0——与 E 的 C12 是同一个缺陷的两个实例。故 C13 真跑它的三态：
       degraded（无参数 + 工作树无文件）⇒ exit=0 且明示「本次未做校验」；
       typo（显式给了不可用目录）⇒ 非零退出，不得套用「已归档」说法；
       broken（文件存在但解析不出 `enum Inbound`）⇒ 非零退出并说明「提取不到」。
     教训：修了一处同族缺陷，必须把同族其余成员一起收，否则锁只锁住了自己写的那份。
  H. **「文件在」不等于「读得出来」**（A.28 补 C14/C15）：归档里 `src/bridge.rs` 是
     **目录**时 `os.path.exists()` 仍为 True，`open()` 抛 PermissionError（Windows）——
     两个工具都直接把解释器栈糊到读者脸上。退出码恰好也非零，所以「非零退出」那条
     断言抓不住；必须断言**归因**：C14（ledger-complete）/ C15（coverage-reach）要求
     先打印「读取失败：<原因>」，且**只有**真读失败才打这一行——「读得到但没有命令臂」
     绝不能也自称「读取失败」，那会把「你给的是个目录」误导成「提取口径失效」。
     教训：`exists()` 只回答「这个名字有没有东西」，不回答「它是不是可读的文件句柄」。

     实测七个变异体（空解析回落新架构 / 解析失败也当降级 / 候选只按存在性 /
     分母打印取新架构数 / region 严格解码 / typo 三态退回两态 / ledger-complete
     typo 分支短路）分别被 2/3/1/2/1/3/1 条断言抓住，还原后 0 条。
     A.28 追加第九/第十个变异体（`region()` 不记录读失败原因 / ledger-complete
     回退成 open 直接抛），分别被 C15 / C14 抓住 1 条。

**为什么主体是静态锁而不是跑工具**：与仓库既有 `tools/check-*.cjs`（解析源码核对
桥协议/门面，不启动进程）同源。本会话受限沙箱里脚本再 spawn「长任务」子进程
（`subprocess` 重定向到文件、等待退出）曾既不返回也不产出、父进程空转烧 CPU——
需要子进程的冒烟/回归必须由外层 pwsh 逐个直跑。**但 C6 的短探针例外且已实测**：
`python -c/import` 级子进程在本机 0.3s 内正常返回（同批 `subprocess.run` 带
60s 超时兜底，失败如实上报而非静默放行）。工具的真实 exit 码仍由外层逐条复核（台账 §0）。

用法：python tools/check-coverage-tools.py
"""
import os
import re
import shutil
import sys

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
TOOLS_DIR = os.path.join(ROOT, "tools")
LEDGER = os.path.join(ROOT, "docs", "superpowers", "specs",
                      "2026-10-14-gui-poc-parity-ledger.md")
COVERAGE_REACH = os.path.join(TOOLS_DIR, "coverage-reach.py")
LEDGER_COMPLETE = os.path.join(TOOLS_DIR, "check-ledger-complete.py")
# 守卫只看意图不苛求引号风格（本目录的 python 工具单/双引号并用）
GUARD_MARKERS = ("reconfigure(", "utf-8")

# 台账里两种写法都要能解析：命令列 `python xxx.py`、来源列 `tools/xxx.py`
LEDGER_PATH_PATTERNS = (
    re.compile(r"python\s+([\w./\\-]+\.py)"),
    re.compile(r"`([\w./-]*tools/[\w./-]+\.py)`"),
)


def unencodable(text, enc="cp936"):
    """该编码编不出的字符 -> 首次出现行号。用于判定打印是否有崩溃风险。"""
    found = {}
    for lineno, line in enumerate(text.splitlines(), 1):
        for ch in line:
            if ch in found:
                continue
            try:
                ch.encode(enc)
            except UnicodeEncodeError:
                found[ch] = lineno
    return found


def check_ledger_paths():
    """断言 A：台账引用的工具路径必须存在。"""
    if not os.path.exists(LEDGER):
        return [f"台账不存在：{os.path.relpath(LEDGER, ROOT).replace(os.sep, '/')}"]
    text = open(LEDGER, encoding="utf-8", errors="replace").read()
    problems, seen = [], set()
    for lineno, line in enumerate(text.splitlines(), 1):
        for pat in LEDGER_PATH_PATTERNS:
            for m in pat.finditer(line):
                rel = m.group(1).replace("\\", "/")
                if (rel, lineno) in seen:
                    continue
                seen.add((rel, lineno))
                if not os.path.exists(os.path.join(ROOT, rel)):
                    problems.append(
                        f"台账第 {lineno} 行引用的脚本不存在：{rel}")
    return problems


def check_tool_guards():
    """断言 B：会打印 cp936 编不出字符的 python 工具必须带 UTF-8 守卫。"""
    tools = []
    for dirpath, _dirnames, filenames in os.walk(TOOLS_DIR):
        for fn in filenames:
            if fn.endswith(".py"):
                tools.append(os.path.join(dirpath, fn))
    tools.sort()
    problems, notes = [], []
    for path in tools:
        rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
        text = open(path, encoding="utf-8", errors="replace").read()
        risky = unencodable(text)
        guarded = all(m in text for m in GUARD_MARKERS)
        if guarded:
            if risky:
                notes.append(
                    f"{rel}: 已带 UTF-8 守卫（含 {len(risky)} 个 cp936 编不出的字符）")
            else:
                notes.append(f"{rel}: 已带 UTF-8 守卫")
        elif risky:
            detail = "、".join(f"{ch}（第 {ln} 行）" for ch, ln in risky.items())
            problems.append(
                f"{rel}: 缺 UTF-8 输出守卫，且会打印 cp936 编不出的字符"
                f" → 中文控制台必 UnicodeEncodeError：{detail}")
        else:
            problems.append(
                f"{rel}: 缺 UTF-8 输出守卫 → 中文输出在 UTF-8 读取方（管道 / 本会话 "
                f"harness）成乱码，§0 的「可复现」读不出来")
    return tools, problems, notes


def check_reach_degradation():
    """断言 C：coverage-reach.py 的老分母降级必须显式记账、且不自证。"""
    if not os.path.exists(COVERAGE_REACH):
        return ["tools/coverage-reach.py 不存在（§0 复现口径的另一半）"]
    text = open(COVERAGE_REACH, encoding="utf-8", errors="replace").read()
    problems = []
    # C1 降级必须记进变量，而不是就地 cmds = sorted(impl) 混过去。
    # A.27 起「老分母为空」拆成三态（缺路径且未指定 / 存在但解析失败 / 显式指定却不可用），
    # 记账必须三态都在，否则「文件在、解析器坏了」或「路径打错」会被当成
    # 「文件已归档」静默降级——两种都属于「把不同原因说成同一个」。
    if "degraded = not cmds and not exists and not explicit" not in text:
        problems.append(
            "coverage-reach.py: 缺 `degraded = not cmds and not exists and not explicit` "
            "降级记账——老分母不可得时静默改用新架构分母，EXPECT_OLD 比对会变成自己比自己")
    if "broken = not cmds and exists" not in text:
        problems.append(
            "coverage-reach.py: 缺 `broken = not cmds and exists`——老架构文件存在但提取"
            "不到命令（解析口径失效）会被当成「文件缺失」的降级态放行，exit=0")
    # C1b 显式指定了路径却不可用必须单独成第三态（A.27 第三处：打错路径被当成
    # 「已归档到仓库外」这句仓库事实，且 exit=0 静默通过）。
    if "typo = not cmds and not exists and explicit" not in text:
        problems.append(
            "coverage-reach.py: 缺 `typo = not cmds and not exists and explicit` 第三态——"
            "用户显式指定的归档路径不存在时会被当成「已归档到仓库外」降级放行（exit=0），"
            "一次误配置看起来像一次正常降级")
    # C2 老侧漂移比对必须在非降级态才做
    if "if not degraded and len(cmds) != EXPECT_OLD" not in text:
        problems.append(
            "coverage-reach.py: 老侧漂移比对未加 `not degraded` 门控——降级态下"
            "`len(cmds)` 来自新架构，告警恒不触发")
    # C3 降级态必须向读者挑明「宿主臂一列无信息」
    if "本次为降级态" not in text:
        problems.append(
            "coverage-reach.py: 降级态未在输出里标注——读者会把「宿主臂全有」"
            "误读成老侧校验结论")
    # C4 同族：check-ledger-complete.py 的降级态也必须挑明「本次什么都没校验」
    if os.path.exists(LEDGER_COMPLETE):
        lt = open(LEDGER_COMPLETE, encoding="utf-8", errors="replace").read()
        if "本次未做任何台账完整性校验" not in lt:
            problems.append(
                "check-ledger-complete.py: 降级态只打印「跳过」，未明示"
                "「本次未做任何校验」——exit=0 会被当成 75 条已核对")
    else:
        problems.append("tools/check-ledger-complete.py 不存在（§0 复现口径缺一环）")
    # C5 「宣称的恢复路径」必须真的可执行：降级态文案让人「从 Git HEAD 取回
    # src/bridge.rs」，若工具只认工作树死路径（无 argv / 无环境变量入口），
    # 唯一做法就是把归档文件拷回工作树——那会变成可被误提交的未跟踪文件。
    # 断言 = 必须存在外部指向入口（argv 或环境变量），且该变量名在文案里出现。
    has_env_entry = "CRABPAD_OLD_BRIDGE" in text and "os.environ" in text
    has_argv_entry = "sys.argv[1]" in text
    if not (has_env_entry or has_argv_entry):
        problems.append(
            "coverage-reach.py: 缺老架构归档的**外部指向入口**（argv/env）——"
            "降级文案说的「取回 src/bridge.rs 再跑」实际只能拷回工作树，"
            "会让归档文件变成可误提交的未跟踪文件")
    # C5b 防形式化绕过：光有 argv/env 字样不够——解析结果必须真的赋给 OLD_BRIDGE，
    # 否则「写了解析函数但没人调用」也能骗过 C5（静态锁能被字面绕过的固有限制）。
    if "OLD_BRIDGE = _resolve_old_bridge()" not in text:
        problems.append(
            "coverage-reach.py: 外部指向入口的解析结果未赋给 `OLD_BRIDGE`——"
            "解析函数存在但没生效，C5 可被字面绕过")
    # C5c 防「赋值后再覆盖」：C5b 只要求那一行字面存在，`OLD_BRIDGE = _resolve_old_bridge()`
    # 后面再接一行 `OLD_BRIDGE = <工作树死路径>` 就能保留字面而入口彻底失效（已实测可绕过）。
    # 结构断言 = 模块顶层对 `OLD_BRIDGE` 的赋值必须**有且仅有一次**。
    assigns = [
        ln.strip() for ln in text.splitlines()
        if ln.startswith("OLD_BRIDGE") and "=" in ln
    ]
    if len(assigns) != 1:
        problems.append(
            f"coverage-reach.py: 模块顶层对 `OLD_BRIDGE` 赋值 {len(assigns)} 次"
            "（应为 1 次）——赋值后再覆盖会让外部指向入口静默失效，"
            "C5/C5b 的字面判据可被此种写法绕过")
    # C6 **行为锁**：C1–C5c 全是字面判据，实测仍有绕过空间——把 `_resolve_old_bridge`
    # 末尾的 `return cand` 改成返回工作树死路径，三处字面全在、C5b/C5c 全绿，而入口
    # 已彻底失效。故补一条真正跑起来的自测：造一个只含 `src/bridge.rs` 的临时归档目录，
    # 以 argv 指向它、在该子进程里 import coverage-reach 并读回 `OLD_BRIDGE`，
    # 断言它等于该目录下的 bridge.rs。这才是「入口真的生效」的判据。
    problems.extend(_behavioral_old_bridge_probe())
    # C7–C12 **数据来源行为锁**（A.27）：C6 只证明「路径解析到哪个文件」，没证明
    # 「打印出来的老分母真的来自那个文件」。实测两种绕过：
    #   C-1：`old_commands()` 解析为空就 `return implemented_commands()`——文件不存在时
    #        表头仍打出「老架构入站命令: 75」（其实是新架构的数），降级文案消失、exit=0、
    #        C1–C6 全绿（C1 的 `degraded = not cmds` 字面还在，只是永不成立）。
    #   E/F：文件**存在**但解析不出命令时也走「跳过」并 exit=0——最该报错的解析失效被
    #        说成「已归档」；且归档根目录里 src/bridge.rs 与顶层 bridge.rs 同时存在时
    #        按存在性取首个，可能拿到假的那份再误报「找不到」。
    # 第六处（C11，本轮自查追加）：`region()` 严格 utf-8 解码 + 只 catch OSError，
    #        归档指向二进制文件时抛 UnicodeDecodeError traceback——退出码恰好看似正确（1）
    #        但归因从「该文件不是旧宿主 bridge.rs」变成解释器栈，等于把错误信息丢光。
    # 故补六条真跑工具的行为断言（含输入→核对打印的分母数字与退出码）。
    problems.extend(_behavioral_data_source_probe())
    # C13 同族：check-ledger-complete.py 也是「显式给路径」的工具，
    # A.27 实测它对「显式传入不存在目录」也输出「已归档到仓库外」并 exit=0——
    # 与 coverage-reach.py 完全同一个失效模式（同族修正必须一起收）。
    problems.extend(_behavioral_ledger_complete_probe())
    return problems


def _run_reach(arc=None, env_arc=None):
    """跑一遍 coverage-reach.py，返回 (returncode, stdout+stderr)。

    arc=None ⇒ 不带 argv[1]（模拟「用户没指定外部路径」）；
    env_arc  ⇒ 用 CRABPAD_OLD_BRIDGE 指向（模拟 env 入口）。
    两种显式入口都要能把「路径不存在」与「仓库事实上的归档缺失」分开。
    """
    import subprocess

    env = {k: v for k, v in os.environ.items() if k != "CRABPAD_OLD_BRIDGE"}
    if env_arc is not None:
        env["CRABPAD_OLD_BRIDGE"] = env_arc
    argv = [sys.executable, COVERAGE_REACH]
    if arc is not None:
        argv.append(arc)
    proc = subprocess.run(
        argv,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=120,
        cwd=TOOLS_DIR,
        env=env,
    )
    return proc.returncode, (proc.stdout or "") + (proc.stderr or "")


def _behavioral_data_source_probe():
    """C7–C12：断言打印出的老分母确实取自给定归档，且「解析失败 / 真缺失 / 显式路径不可用」三态可区分。"""
    import tempfile

    old_denominator = "老架构入站命令: "

    def arms(n, prefix="probe"):
        # 口径要求：`top_arm_names()` 先按首个 `"ready" =>` 臂的缩进定基准，再同缩进收臂
        # （否则分组臂/嵌套臂会混进来）。故夹具必须带 `"ready"`，总数仍为 n。
        names = ["ready"] + [f"{prefix}{i}" for i in range(1, n)]
        body = "".join(f'        "{nm}" => None,\n' for nm in names)
        return ("pub fn parse_inbound(s: &str) -> Option<()> {\n"
                "    match s {\n" + body + "        _ => None,\n    }\n}\n")

    results = []
    tmp = None
    try:
        tmp = tempfile.mkdtemp(prefix="crabpad-datasource-")

        # C7 归档里只有 2 条臂 ⇒ 打印的老分母必须是 2（否则分母不是取自归档）
        arc7 = os.path.join(tmp, "two")
        os.makedirs(os.path.join(arc7, "src"), exist_ok=True)
        with open(os.path.join(arc7, "src", "bridge.rs"), "w", encoding="utf-8") as f:
            f.write(arms(2))
        rc, out = _run_reach(arc7)
        if rc != 0:
            results.append(f"coverage-reach.py: C7 假归档（2 条臂）退出 {rc}，应 0")
        elif old_denominator + "2 " not in out:
            got = [ln for ln in out.splitlines() if ln.startswith(old_denominator)]
            results.append(
                "coverage-reach.py: C7 假归档（2 条臂）打印的老分母不是 2"
                f"（实际行：{got[:1] or '无'}）——分母未取自归档，等于自证")

        # C8 归档存在但解析不出命令 ⇒ 必须非零退出并说「是缺陷」，不能当降级放行
        arc8 = os.path.join(tmp, "broken")
        os.makedirs(os.path.join(arc8, "src"), exist_ok=True)
        with open(os.path.join(arc8, "src", "bridge.rs"), "w", encoding="utf-8") as f:
            f.write("pub fn unrelated() {}\n")
        rc, out8 = _run_reach(arc8)
        if rc == 0:
            results.append(
                "coverage-reach.py: C8 老架构文件存在但解析不出命令时 exit=0——"
                "把「解析口径失效」混成「文件已归档」的降级态放行")
        elif "存在，但从中提取不到任何入站命令" not in out8:
            results.append(
                "coverage-reach.py: C8 解析失败态未向读者说明「存在但提取不到」"
                f"（输出：{out8.strip().splitlines()[:1]}）")

        # C9 归档里 src/bridge.rs 是假文件、顶层 bridge.rs 才是真的 ⇒ 必须选中能解析的那份
        arc9 = os.path.join(tmp, "ambig")
        os.makedirs(os.path.join(arc9, "src"), exist_ok=True)
        with open(os.path.join(arc9, "src", "bridge.rs"), "w", encoding="utf-8") as f:
            f.write("pub fn unrelated() {}\n")
        with open(os.path.join(arc9, "bridge.rs"), "w", encoding="utf-8") as f:
            f.write(arms(3, "top"))
        rc, out = _run_reach(arc9)
        if rc != 0:
            results.append(
                f"coverage-reach.py: C9 归档 src/ 是假文件、顶层是真文件时退出 {rc}——"
                "候选只按存在性取首个，拿到假文件后误报「找不到」")
        elif old_denominator + "3 " not in out:
            got = [ln for ln in out.splitlines() if ln.startswith(old_denominator)]
            results.append(
                "coverage-reach.py: C9 未选中含 `fn parse_inbound` 的那份候选"
                f"（实际行：{got[:1] or '无'}），期望分母 3")

        # C10 真正的降级态（**用户没指定外部路径**、工作树里也确实没有）
        # 仍须 exit=0 且标注「不可用（未校验）」。
        rc, out = _run_reach()  # 不带 argv[1]
        if rc != 0:
            results.append(
                f"coverage-reach.py: C10 未指定外部路径且工作树无 bridge.rs 时退出 {rc}，"
                "应降级 exit=0（否则「仓库事实上的归档缺失」会被当成错误）")
        elif "不可用（bridge.rs 已归档，未校验）" not in out:
            results.append(
                "coverage-reach.py: C10 文件确实缺失时未标注「不可用（未校验）」")

        # C12 显式指定了路径、但该路径下没有可解析的 bridge.rs ⇒ 必须**非零退出**并
        # 说清「你给的路径有误」，不能套用「已归档到仓库外」这句仓库事实（A.27 第三处）。
        # 实测旧实现：`python tools/coverage-reach.py D:\no\such\archive` ⇒ exit=0 +
        # 「跳过：找不到老架构权威面 …（融合后已归档到仓库外…）」——打错路径被当成正常降级。
        arc12 = os.path.join(tmp, "empty-explicit")  # 目录存在但无 bridge.rs
        os.makedirs(arc12, exist_ok=True)
        for label, kw in (("argv", {"arc": arc12}),
                          ("env", {"env_arc": os.path.join(tmp, "no-such-at-all")})):
            rc, out = _run_reach(**kw)
            if rc == 0:
                results.append(
                    f"coverage-reach.py: C12 显式指定（{label}）的路径不可用时 exit=0——"
                    "把「路径打错」混成「已归档」的仓库事实降级放行")
            elif "跳过：找不到老架构权威面" in out:
                results.append(
                    f"coverage-reach.py: C12 显式指定（{label}）的路径不可用，却仍走"
                    "「跳过：找不到老架构权威面」的降级文案（那是未指定路径时的仓库事实）")

        # C15 归档候选「存在但读不出来」（目录 / 权限 / 设备）与「读得到但没有命令臂」
        # 都走 broken 非零退出，但**归因必须能区分**：前者要先说「读取失败：<原因>」，
        # 否则「用户给的是个目录」会被读成「提取口径失效」，把人支到错误的方向去查。
        arc15 = os.path.join(tmp, "dirbridge2")
        os.makedirs(os.path.join(arc15, "src", "bridge.rs"), exist_ok=True)
        rc, out = _run_reach(arc15)
        if "Traceback (most recent call last)" in out:
            results.append(
                "coverage-reach.py: C15 归档内 `src/bridge.rs` 是目录时抛 traceback——"
                "应走 broken 归因")
        elif rc == 0:
            results.append(
                "coverage-reach.py: C15 归档不可读时 exit=0，应与 broken 一致非零退出")
        elif "读取失败" not in out:
            results.append(
                "coverage-reach.py: C15 归档不可读时未说明读取失败原因，"
                "会被误读成「提取口径失效」"
                f"（输出：{out.strip().splitlines()[:1]}）")
        elif "读取失败" in out8:
            results.append(
                "coverage-reach.py: C15 「读得到但没有命令臂」也报了「读取失败」——"
                "两种原因又被折叠成一个")

        # C11 归档文件是二进制/非 UTF-8 ⇒ 必须走 broken 的非零退出，而不是抛 UnicodeDecodeError
        # traceback（A.27 实测：`region()` 严格 utf-8 解码在二进制输入上崩栈退出 1，读者拿到的是
        # 解释器栈而不是「存在但提取不到命令」——错误种类对但**归因信息全丢**，且看起来像工具坏了）。
        arc11 = os.path.join(tmp, "binary")
        os.makedirs(os.path.join(arc11, "src"), exist_ok=True)
        with open(os.path.join(arc11, "src", "bridge.rs"), "wb") as f:
            f.write(bytes(range(256)))
        rc, out = _run_reach(arc11)
        if "Traceback (most recent call last)" in out:
            results.append(
                "coverage-reach.py: C11 归档是非 UTF-8 二进制时抛 traceback"
                "（`region()` 严格解码未容 UnicodeDecodeError）——应走 broken 分支并给出归因")
        elif rc == 0:
            results.append(
                "coverage-reach.py: C11 归档是非 UTF-8 二进制时 exit=0，应与 broken 一致非零退出")
    except Exception as exc:  # noqa: BLE001
        results.append(f"coverage-reach.py: 数据来源行为探针无法执行（{exc!r}）")
    finally:
        if tmp:
            shutil.rmtree(tmp, ignore_errors=True)
    return results


def _run_ledger_complete(arc=None):
    """跑一遍 check-ledger-complete.py，返回 (returncode, stdout+stderr)。"""
    import subprocess

    argv = [sys.executable, LEDGER_COMPLETE]
    if arc is not None:
        argv.append(arc)
    proc = subprocess.run(
        argv,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=120,
        cwd=TOOLS_DIR,
    )
    return proc.returncode, (proc.stdout or "") + (proc.stderr or "")


def _behavioral_ledger_complete_probe():
    """C13：check-ledger-complete.py 的三态（degraded / broken / typo）也要真跑核对。

    A.27 实测旧实现：`check-ledger-complete.py <不存在的目录>` ⇒ exit=0 + 输出
    「跳过：找不到旧宿主 src/bridge.rs（<那个目录>/src/bridge.rs）；融合后该文件已
    归档到仓库外…」——把「你给的路径打错」说成了仓库事实，与 coverage-reach.py 的
    C12 是同一失效模式的同族实例（一处修了另一处必须同步收）。
    """
    import tempfile

    results = []
    tmp = None
    try:
        tmp = tempfile.mkdtemp(prefix="crabpad-ledger-probe-")

        # ① degraded：无参数 + 工作树无 src/bridge.rs ⇒ exit=0 + 必须明示「本次未校验」
        rc, out = _run_ledger_complete()
        if rc != 0:
            results.append(
                f"check-ledger-complete.py: C13 无参数且工作树无 bridge.rs 时退出 {rc}，"
                "应降级 exit=0")
        elif "本次未做任何台账完整性校验" not in out:
            results.append(
                "check-ledger-complete.py: C13 降级态未明示「本次未做任何台账完整性校验」")

        # ② typo：显式传入不存在的归档目录 ⇒ 必须非零退出且不得套用「已归档」说法
        rc, out = _run_ledger_complete(os.path.join(tmp, "does-not-exist"))
        if rc == 0:
            results.append(
                "check-ledger-complete.py: C13 显式指定不存在的归档目录时 exit=0——"
                "把「路径打错」混成「已归档到仓库外」的仓库事实降级放行")
        elif "跳过：找不到旧宿主 src/bridge.rs" in out:
            results.append(
                "check-ledger-complete.py: C13 显式指定的路径不可用，却仍走"
                "「跳过：找不到旧宿主…」降级文案（那是未提供参数时的仓库事实）")

        # ③ broken：显式传入存在但解析不出 enum Inbound 的文件 ⇒ 必须非零退出
        arc = os.path.join(tmp, "broken")
        os.makedirs(os.path.join(arc, "src"), exist_ok=True)
        with open(os.path.join(arc, "src", "bridge.rs"), "w", encoding="utf-8") as f:
            f.write("pub fn unrelated() {}\n")
        rc, out = _run_ledger_complete(arc)
        if rc == 0:
            results.append(
                "check-ledger-complete.py: C13 归档文件存在但提取不到 `enum Inbound` 时"
                "exit=0——解析口径失效被当成降级放行")
        elif "提取不到" not in out:
            results.append(
                "check-ledger-complete.py: C13 解析失败态未说明「提取不到 enum Inbound」")

        # ④ 归档候选「存在但读不出来」⇒ 必须走 broken 归因（非零 + 说清读取失败），
        #    不得抛解释器栈。A.28 实测旧实现：`src/bridge.rs` 是**目录**时
        #    `open()` 抛 PermissionError（Windows），整工具崩栈退出 1——退出码对，
        #    但读者拿到的是 traceback 而不是「你指的这份归档不可读」。
        dir_arc = os.path.join(tmp, "dirbridge")
        os.makedirs(os.path.join(dir_arc, "src", "bridge.rs"), exist_ok=True)
        rc, out = _run_ledger_complete(dir_arc)
        if "Traceback (most recent call last)" in out:
            results.append(
                "check-ledger-complete.py: C14 归档里 `src/bridge.rs` 是目录时抛 traceback"
                "（`enum_variants()` 只判 exists 就 open）——应走 broken 归因")
        elif rc == 0:
            results.append(
                "check-ledger-complete.py: C14 归档不可读时 exit=0，应与 broken 一致非零退出")
        elif "读取失败" not in out:
            results.append(
                "check-ledger-complete.py: C14 归档不可读时未说明读取失败原因"
                f"（输出：{out.strip().splitlines()[:1]}）")

        # ⑤ 真归档仍须真的校验（75 条全提及）—— 只在能取到 HEAD 版 bridge.rs 时才验？
        #    不：本条依赖 Git 历史，跨环境不稳，故只验三态，不验成功路径（成功路径由
        #    外层「恢复真实台账核对」手工实证，记录在台账 §0）。
    except Exception as exc:  # noqa: BLE001
        results.append(f"check-ledger-complete.py: C13 探针无法执行（{exc!r}）")
    finally:
        if tmp:
            shutil.rmtree(tmp, ignore_errors=True)
    return results


def _behavioral_old_bridge_probe():
    """C6：在子进程里用 argv/env 指向临时归档，断言 OLD_BRIDGE 真的解析过去。"""
    import subprocess
    import tempfile

    sentinel = "pub enum Inbound { ProbeOnly }"
    results = []
    try:
        tmp = tempfile.mkdtemp(prefix="crabpad-oldbridge-")
        arc = os.path.join(tmp, "archive")
        os.makedirs(os.path.join(arc, "src"), exist_ok=True)
        with open(os.path.join(arc, "src", "bridge.rs"), "w", encoding="utf-8") as f:
            f.write(sentinel)
        expected = os.path.join(arc, "src", "bridge.rs")

        # 子进程脚本：先摆好 argv / env，再 import 目标模块（其模块级会解析 OLD_BRIDGE）。
        # 注意：模块把 `sys.argv[1]` 当候选路径，故探针必须在 import **前**把自己的
        # argv 改写成 [`<probe>`] 或 [`<probe>`, `<archive>`]——运行时若直接把自己真实的
        # argv 全量传给它，`argv[1]` 就变成模块自身路径（上一版正是踩了这个）。
        probe_src = (
            "import importlib.util, sys\n"
            "module_path = sys.argv[1]\n"
            "sys.argv = sys.argv[1:]\n"  # 交给模块的 argv = [<module>] 或 [<module>, <archive>]
            "spec = importlib.util.spec_from_file_location('reach_probe', module_path)\n"
            "m = importlib.util.module_from_spec(spec)\n"
            "spec.loader.exec_module(m)\n"
            "print(m.OLD_BRIDGE)\n"
        )
        probe_path = os.path.join(tmp, "probe.py")
        with open(probe_path, "w", encoding="utf-8") as f:
            f.write(probe_src)

        for label, extra in (
            ("argv", {"args": [sys.executable, probe_path, COVERAGE_REACH, arc]}),
            (
                "env",
                {
                    "args": [sys.executable, probe_path, COVERAGE_REACH],
                    "env": {**os.environ, "CRABPAD_OLD_BRIDGE": arc},
                },
            ),
        ):
            proc = subprocess.run(
                extra["args"],
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                timeout=60,
                env=extra.get("env"),
                cwd=TOOLS_DIR,
            )
            out = (proc.stdout or "").strip()
            if proc.returncode != 0:
                results.append(
                    f"coverage-reach.py: 行为探针（{label}）子进程退出 {proc.returncode}"
                    f"——无法证明外部指向入口生效：{(proc.stderr or '')[-300:]}")
            elif os.path.normcase(os.path.normpath(out)) != os.path.normcase(
                os.path.normpath(expected)
            ):
                results.append(
                    f"coverage-reach.py: 行为探针（{label}）解析出 `{out}`，"
                    f"期望 `{expected}`——外部指向入口未真正生效"
                    "（`_resolve_old_bridge()` 的返回值被丢弃或覆盖）")
    except Exception as exc:  # noqa: BLE001 —— 环境异常也要如实报告，不静默放行
        results.append(f"coverage-reach.py: 行为探针无法执行（{exc!r}）")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return results


def main():
    ledger_problems = check_ledger_paths()
    tools, guard_problems, notes = check_tool_guards()
    reach_problems = check_reach_degradation()

    print("断言 A — 台账 §0 引用的工具路径可解析")
    if ledger_problems:
        for p in ledger_problems:
            print(f"  ✗ {p}")
    else:
        print("  ✓ 台账内每个工具路径都存在")

    print(f"断言 B — tools/ 下 {len(tools)} 个 python 工具的输出编码安全")
    for n in notes:
        print(f"  · {n}")
    for p in guard_problems:
        print(f"  ✗ {p}")

    print("断言 C — 工具降级态显式记账且不自证")
    if reach_problems:
        for p in reach_problems:
            print(f"  ✗ {p}")
    else:
        print("  ✓ coverage-reach 降级记账/比对门控/读者提示/入口唯一赋值"
              " + C6 行为探针实证入口生效"
              " + C7–C12 数据来源探针（假归档分母/解析失败非零退出/候选优先级/真缺失降级/二进制不崩栈/显式路径不可用非零退出）"
              " + C13 同族 ledger-complete 三态（degraded exit0 / typo 非零 / broken 非零）"
              " + C14/C15 不可读归档（目录/权限）须归因「读取失败」且不与「读得到但无命令臂」折叠"
              " + ledger-complete 明示未校验")

    problems = ledger_problems + guard_problems + reach_problems
    print()
    if problems:
        print(f"✗ 口径锁未通过：{len(problems)} 处问题")
        return 1
    print("✓ 口径锁通过：台账引用可解析，且所有工具在中文控制台下不会崩")
    return 0


if __name__ == "__main__":
    sys.exit(main())