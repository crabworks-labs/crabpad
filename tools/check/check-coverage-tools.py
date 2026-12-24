#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""台账 §0「复现口径」口径锁：引用可解析 + 工具输出读得出来 + 降级三态不折叠。

**为什么锁这个**：§0 是整份台账的地基——「每一项的判定都能用下面几条命令之一重放」。
但这份口径自身先后失守过三处（同一失效模式：声称可重放、实际不能）：
  1. 覆盖率工具在 GBK 控制台（Windows 中文区默认 cp936）打印 "✓" 抛
     `UnicodeEncodeError`、exit=1（任一域 100% 覆盖时必现）——A.23 已修；
  2. 同一守卫**没有跟着修到**同族工具（A.23 实测 reach/sheet 两处仍在）；
  3. §0 写的命令**路径不存在**，照抄只会拿到 exit=2。

2026-10-23 第十五批 C：四条覆盖率/台账工具与 CSS 规则表编译器已并入 Rust
（现位于 `crates/crabpad-check/src/`，控制台壳 `target/release/crabpad-check.exe`），
上面第 1/2 类失效随之消失——`println!` 直写 UTF-8 字节，不查控制台代码页，没有 cp936 崩面。
**本文件因此从「静态字面锁为主」改为「行为锁为主」**：光靠「工具不再用 python 写」
不构成判据，判据是「真起子进程跑工具、核对打印的数字与退出码」。

断言清单（C 族全部真跑 `crabpad-check.exe`，逐条对账退出码 + 输出文案）：
  A. 台账 §0 表格里出现的每个工具引用都必须真实存在（`python x.py` /
     `` `tools/x.py` `` / `crabpad-check.exe <子命令>` / `node tools/x.cjs`）。
     **只扫 §0 那一节**：§0 才是「可重放」那句承诺的落点；历史行（A.23–A.28 的过程
     记录）里提到的 .py 已按批次删除，把它们算进判据等于要求台账永不改老账。
  B. 本仓 tools/ 与同级独立宿主 ../crabkit/tools/ 的 python 工具必须带 UTF-8 输出守卫。
  B′. 工具壳的中文输出必须**能严格 UTF-8 解码**：C 族判据全是字符串匹配，若工具退回
     ANSI/GBK 字节，匹配会「查无此文案」，读者看到的是「工具没打印归因」而不是
     「编码不对」。所以匹配之前先严格解一次。
  C. 老分母三态（degraded / broken / typo）必须**互斥且可区分**，且降级态不得自证：
     C6′ 外部指向入口真的生效——argv、env 各指一份归档，打印的老分母必须等于
         **各自那份**的臂数；两者同时给出时 argv 必须赢（入口优先级也是判据）。
         A.26b 的原型是「import 模块读回 `OLD_BRIDGE`」，Rust 壳没有可 import 的
         模块级变量，故换成更强的同型判据：直接看打印出来的数字来自哪份归档。
     C7  假归档（2 条臂）⇒ 打印的老分母必须是 2（否则分母另有来源 = 自证）；
     C8  归档存在但提取不到命令 ⇒ 非零退出并说「存在，但从中提取不到任何入站命令」，
         不能混成「文件已归档」的降级态 exit=0；
     C9  归档内 `src/bridge.rs` 是假文件、顶层 `bridge.rs` 是真的 ⇒ 必须选中含
         `fn parse_inbound` 的那份（只按存在性取首个会拿到假的再误报「找不到」）；
     C10 未指定外部路径且工作树确实没有 ⇒ 降级 exit=0 并标
         「不可用（bridge.rs 已归档，未校验）」；
     C11 归档是**非 UTF-8 二进制** ⇒ 必须走 broken 的非零退出并给出归因，不得崩栈
         （python 时代是 `UnicodeDecodeError` traceback；Rust 时代对应 panic 栈）；
     C12 **显式指定**（argv/env）却不可用 ⇒ 非零退出，且不得套用「跳过：找不到老架构
         权威面」那句仓库事实（把误配置说成一次正常降级）；
     C13 同族 `ledger-complete` 三态亦须真跑核对（无参数且无文件 ⇒ exit=0 且明示
         「本次未做任何台账完整性校验」/ 显式给不可用路径 ⇒ 非零且不套「已归档」/
         存在但提取不到 `enum Inbound` ⇒ 非零并说「提取不到」）；
     C14/C15 **「文件在」不等于「读得出来」**：归档里 `src/bridge.rs` 是**目录**时，
         两工具都必须非零退出并归因「读取失败：<原因>」；而「读得到但没有命令臂」
         （C8 那份）**不得**也出现「读取失败」——两种原因折叠会把「你给的是个目录」
         误导成「提取口径失效」，把人支到错误的方向（A.28 实测）。
  D. 一条历史上**无法行为化**的锁保留字面判据：老侧漂移比对必须在非降级态才做
     （`if !degraded && cmds.len() != EXPECT_OLD`）。当时降级态下 `cmds` 取自新架构，
     而新架构恰好也是 75，删掉门控后的输出逐字节相同，只有源码字面能抓。
     **教训的延续**：静态锁必须配行为探针（A.26b），但反过来不成立——凡只能静态锁的
     判据都要写明「为什么行为抓不住」，否则下一个人会以为它已被行为覆盖。

历史上这九条判据分别被七个变异体（空解析回落新架构 / 解析失败也当降级 / 候选只按存在性 /
分母打印取新架构数 / region 严格解码 / typo 两态化 / ledger-complete typo 短路）与
A.28 的两个变异体（不记录读失败原因 / 回退成 open 直接抛）抓住，还原后 0 条。

**为什么主体仍是外部驱动脚本而不是 Rust 自测**：口径锁的作用对象是「工具的输出与退出码」，
若由工具自己断言自己，就成了「用自己的数自证自己」——正是 A.26 收缴的那类失效。
`crates/crabpad-check/src/coverage.rs` 内的 `#[test]` 锁的是**解析函数**的行为，
本文件锁的是**成品 CLI** 的行为（进程退出码、控制台文案、归档候选优先级、外部入口优先级）。

用法：python tools/check/check-coverage-tools.py
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "../.."))
def _default_sdk_root():
    preferred = os.path.join(ROOT, "..", "crabkit")
    if os.path.exists(preferred):
        return preferred
    legacy = os.path.join(ROOT, "..", "crabpad-sdk")
    return legacy if os.path.exists(legacy) else preferred


SDK_ROOT = os.path.abspath(os.environ.get("CRABPAD_SDK_DIR") or _default_sdk_root())
TOOLS_DIRS = (os.path.join(ROOT, "tools"), os.path.join(SDK_ROOT, "tools"))
def _selected_target():
    configured = os.environ.get("CARGO_TARGET_DIR")
    if not configured:
        return os.path.join(ROOT, "target")
    return os.path.abspath(configured if os.path.isabs(configured) else os.path.join(ROOT, configured))


SCRATCH = os.path.abspath(os.environ.get("CRABPAD_TEST_TMP") or os.path.join(_selected_target(), "tmp"))
LEDGER = os.path.join(ROOT, "docs", "native-runtime", "parity-ledger.md")
# 守卫只看意图不苛求引号风格（本目录剩余的 python 工具单/双引号并用）
GUARD_MARKERS = ("reconfigure(", "utf-8")

# 带通配符的引用不算具体路径；历史归档的 src/bridge.rs 路径是测试数据，不随源码迁移。
LEDGER_PATH_PATTERNS = (
    re.compile(r"python\s+([\w./\\-]+\.py)"),
    re.compile(r"`([\w./-]*tools/[\w./-]+\.py)`"),
    re.compile(r"node\s+([\w./\\-]+\.cjs)"),
    re.compile(r"`([\w./-]*tools/[\w./-]+\.cjs)`"),
)
LEDGER_SECTION_START = re.compile(r"^##\s*0\.[^\n]*$")
LEDGER_SECTION_END = re.compile(r"^(?:---\s*|##\s)")
CRAB_RE = re.compile(r"crabpad-check\.exe")

OLD_DENOMINATOR = "老架构入站命令: "
DEGRADED_MARK = "不可用（bridge.rs 已归档，未校验）"
BROKEN_MARK = "存在，但从中提取不到任何入站命令"
READ_FAIL_MARK = "读取失败"
SKIP_REACH_MARK = "跳过：找不到老架构权威面"
SKIP_LEDGER_MARK = "跳过：找不到旧宿主 src/bridge.rs"
LEDGER_UNCHECKED_MARK = "本次未做任何台账完整性校验"
LEDGER_NO_VARIANT_MARK = "提取不到"


def tools_exe_path():
    """定位工具壳：显式 env > CARGO_TARGET_DIR > 仓库内 target。"""
    if os.environ.get("CRABPAD_CHECK_EXE"):
        return os.environ["CRABPAD_CHECK_EXE"]
    return os.path.join(_selected_target(), "release", "crabpad-check.exe")


def unencodable(text, enc="cp936"):
    """该编码编不出的字符 -> 首次出现行号。"""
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


def ledger_section():
    """取台账 §0 那一节的行（1 起行号）。文件不存在返回 None。"""
    if not os.path.exists(LEDGER):
        return None
    lines = open(LEDGER, encoding="utf-8", errors="replace").read().splitlines()
    out, started = [], False
    for lineno, line in enumerate(lines, 1):
        if not started:
            if LEDGER_SECTION_START.match(line):
                started = True
                out.append((lineno, line))
            continue
        if LEDGER_SECTION_END.match(line):
            break
        out.append((lineno, line))
    return out


def check_ledger_paths(exe):
    """断言 A：§0 引用的工具/命令必须真实存在（含工具壳本身）。"""
    section = ledger_section()
    if section is None:
        return [f"台账不存在：{os.path.relpath(LEDGER, ROOT).replace(os.sep, '/')}"]
    if not section:
        return ["台账里找不到 `## 0.` 复现口径一节——A 断言失去判据对象"]
    problems, seen = [], set()
    exe_reported = False
    for lineno, line in section:
        for pat in LEDGER_PATH_PATTERNS:
            for m in pat.finditer(line):
                rel = m.group(1).replace("\\", "/")
                if (rel, lineno) in seen:
                    continue
                seen.add((rel, lineno))
                if not os.path.exists(os.path.join(ROOT, rel)):
                    problems.append(f"台账第 {lineno} 行引用的脚本不存在：{rel}")
        if CRAB_RE.search(line) and not exe_reported:
            exe_reported = True
            if not os.path.isfile(exe):
                problems.append(
                    f"台账第 {lineno} 行叫读者跑 `crabpad-check.exe`，但 {exe} 不存在"
                    "（先 cargo build --release --bin crabpad-check）"
                    "——照抄 §0 命令只会拿到 exit=2")
    return problems


def check_tool_guards():
    """断言 B：剩余的 python 工具必须带 UTF-8 守卫。"""
    tools = []
    for directory in TOOLS_DIRS:
        for dirpath, _dirnames, filenames in os.walk(directory):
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
                notes.append(f"{rel}: 已带 UTF-8 守卫（含 {len(risky)} 个 cp936 编不出的字符）")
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


def _run(exe, args, env_arc=None, strict=False):
    """跑工具壳，返回 (returncode, stdout+stderr, 解码/环境错误文本)。"""
    env = {k: v for k, v in os.environ.items() if k != "CRABPAD_OLD_BRIDGE"}
    if env_arc is not None:
        env["CRABPAD_OLD_BRIDGE"] = env_arc
    try:
        proc = subprocess.run(
            [exe] + list(args), capture_output=True, text=True, encoding="utf-8",
            errors="strict" if strict else "replace", timeout=120, cwd=ROOT, env=env,
        )
    except UnicodeDecodeError as exc:
        return None, "", f"输出不是合法 UTF-8：{exc}"
    except Exception as exc:
        return None, "", f"探针无法执行（{exc!r}）"
    return proc.returncode, (proc.stdout or "") + (proc.stderr or ""), ""


def check_output_is_utf8_strict(exe):
    """断言 B′：工具壳输出必须能严格 UTF-8 解码，且中文文案确实在场。"""
    problems = []
    for sub in ("coverage-reach", "ledger-complete"):
        rc, out, err = _run(exe, [sub], strict=True)
        if err:
            problems.append(f"crabpad-check.exe {sub}: {err} → 后续文案匹配失去意义，先修编码")
        elif rc is None:
            problems.append(f"crabpad-check.exe {sub}: {err or '无法执行'}")
        elif not out.strip():
            problems.append(f"crabpad-check.exe {sub}: 解码成功但输出为空，无法证明中文文案在场")
    return problems


def _crash_mark(text):
    return "Traceback (most recent call last)" in text or "panicked at" in text


def _arms(n, prefix="probe"):
    """造 n 条顶层臂的假 bridge.rs；ready 臂固定提取缩进，分组/嵌套臂不混入。"""
    names = ["ready"] + [f"{prefix}{i}" for i in range(1, n)]
    body = "".join(f'        "{nm}" => None,\n' for nm in names)
    return ("pub fn parse_inbound(s: &str) -> Option<()> {\n"
            "    match s {\n" + body + "        _ => None,\n    }\n}\n")


def _fixture_path(file):
    if ".." in file.replace("\\", "/").split("/"):
        raise ValueError("Fixture path rejects parent traversal")
    file = os.path.abspath(file)
    if os.path.commonpath((SCRATCH, file)) != SCRATCH or file == SCRATCH:
        raise ValueError("Fixture path must remain under the external project temp root")
    if os.path.normcase(os.path.realpath(file)) != os.path.normcase(file):
        raise ValueError("Fixture path rejects links")
    return file


def _scratch():
    _fixture_path(os.path.join(SCRATCH, "probe"))
    os.makedirs(SCRATCH, exist_ok=True)
    return SCRATCH


def _write(file, value):
    """Create files only in the selected target/tmp fixture for this run; never overwrite existing paths."""
    file = _fixture_path(file)
    data = value.encode("utf-8") if isinstance(value, str) else value
    fd = os.open(file, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as stream:
        stream.write(data)


def _denominator_line(out):
    for ln in out.splitlines():
        if ln.startswith(OLD_DENOMINATOR):
            return ln
    return ""


def check_reach_behavior(exe):
    """C6′–C12 + C15：真跑 coverage-reach，对账老分母与退出码。"""
    if not os.path.isfile(exe):
        return [f"工具壳不存在：{exe} —— C 族行为锁全部无法执行（缺件不能算绿）"]
    results = []
    tmp = None
    try:
        tmp = tempfile.mkdtemp(prefix="crabpad-datasource-", dir=_scratch())

        def archive(name, n, prefix="probe"):
            arc = os.path.join(tmp, name)
            os.makedirs(os.path.join(arc, "src"), exist_ok=True)
            _write(os.path.join(arc, "src", "bridge.rs"), _arms(n, prefix))
            return arc

        # C7 + C6′ argv：归档只有 2 臂，分母必须是该归档的 2。
        arc7 = archive("two", 2)
        rc, out, _ = _run(exe, ["coverage-reach", arc7])
        if rc != 0:
            results.append(f"coverage-reach: C7 假归档（2 条臂）退出 {rc}，应 0")
        elif OLD_DENOMINATOR + "2 " not in out:
            results.append(
                "coverage-reach: C7 假归档（2 条臂）打印的老分母不是 2"
                f"（实际行：{_denominator_line(out)!r}）——分母未取自归档，等于自证")

        arc_env = archive("env3", 3, "top")
        rc, out, _ = _run(exe, ["coverage-reach"], env_arc=arc_env)
        if rc != 0:
            results.append(f"coverage-reach: C6′ env 入口指向假归档时退出 {rc}，应 0")
        elif OLD_DENOMINATOR + "3 " not in out:
            results.append(
                "coverage-reach: C6′ env（CRABPAD_OLD_BRIDGE）入口未真正生效——"
                f"打印的老分母不是该归档的 3（实际行：{_denominator_line(out)!r}）")

        rc, out, _ = _run(exe, ["coverage-reach", arc7], env_arc=arc_env)
        if rc != 0:
            results.append(f"coverage-reach: C6′ argv+env 同时给出时退出 {rc}，应 0")
        elif OLD_DENOMINATOR + "2 " not in out:
            results.append(
                "coverage-reach: C6′ argv 与 env 同时给出时未采用 argv"
                f"（实际行：{_denominator_line(out)!r}，期望老分母 2 = argv 那份）")

        # C8：文件可读但提取不到命令，是 broken 而非正常降级。
        arc8 = os.path.join(tmp, "broken")
        os.makedirs(os.path.join(arc8, "src"), exist_ok=True)
        _write(os.path.join(arc8, "src", "bridge.rs"), "pub fn unrelated() {}\n")
        rc, out8, _ = _run(exe, ["coverage-reach", arc8])
        if rc == 0:
            results.append(
                "coverage-reach: C8 老架构文件存在但解析不出命令时 exit=0——"
                "把「解析口径失效」混成「文件已归档」的降级态放行")
        elif BROKEN_MARK not in out8:
            results.append(
                f"coverage-reach: C8 解析失败态未向读者说明「存在但提取不到」（输出：{out8.strip().splitlines()[:1]}）")

        arc9 = os.path.join(tmp, "ambig")
        os.makedirs(os.path.join(arc9, "src"), exist_ok=True)
        _write(os.path.join(arc9, "src", "bridge.rs"), "pub fn unrelated() {}\n")
        _write(os.path.join(arc9, "bridge.rs"), _arms(3, "top"))
        rc, out, _ = _run(exe, ["coverage-reach", arc9])
        if rc != 0:
            results.append(
                f"coverage-reach: C9 归档 src/ 是假文件、顶层是真文件时退出 {rc}——"
                "候选只按存在性取首个，拿到假文件后误报「找不到」")
        elif OLD_DENOMINATOR + "3 " not in out:
            results.append(
                "coverage-reach: C9 未选中含 `fn parse_inbound` 的那份候选"
                f"（实际行：{_denominator_line(out)!r}，期望分母 3）")

        rc, out, _ = _run(exe, ["coverage-reach"])
        if rc != 0:
            results.append(
                f"coverage-reach: C10 未指定外部路径且工作树无 bridge.rs 时退出 {rc}，"
                "应降级 exit=0（否则「仓库事实上的归档缺失」会被当成错误）")
        elif DEGRADED_MARK not in out:
            results.append("coverage-reach: C10 文件确实缺失时未标注「不可用（未校验）」")

        # C12：显式错误路径必须非零，并与未指定路径的降级文案互斥。
        arc12 = os.path.join(tmp, "empty-explicit")
        os.makedirs(arc12, exist_ok=True)
        for label, args, env_arc in (
            ("argv", ["coverage-reach", arc12], None),
            ("env", ["coverage-reach"], os.path.join(tmp, "no-such-at-all")),
        ):
            rc, out, err = _run(exe, args, env_arc=env_arc)
            if err:
                results.append(f"coverage-reach: C12（{label}）探针无法执行（{err}）")
            elif rc == 0:
                results.append(
                    f"coverage-reach: C12 显式指定（{label}）的路径不可用时 exit=0——"
                    "把「路径打错」混成「已归档」的仓库事实降级放行")
            elif SKIP_REACH_MARK in out:
                results.append(
                    f"coverage-reach: C12 显式指定（{label}）的路径不可用，却仍走"
                    "「跳过：找不到老架构权威面」的降级文案（那是未指定路径时的仓库事实）")

        # C15：目录和无命令文本虽同为 broken，读取失败归因不能折叠。
        arc15 = os.path.join(tmp, "dirbridge2")
        os.makedirs(os.path.join(arc15, "src", "bridge.rs"), exist_ok=True)
        rc, out, _ = _run(exe, ["coverage-reach", arc15])
        if _crash_mark(out):
            results.append("coverage-reach: C15 归档内 `src/bridge.rs` 是目录时崩栈——应走 broken 归因")
        elif rc == 0:
            results.append("coverage-reach: C15 归档不可读时 exit=0，应与 broken 一致非零退出")
        elif READ_FAIL_MARK not in out:
            results.append(
                "coverage-reach: C15 归档不可读时未说明读取失败原因，会被误读成「提取口径失效」"
                f"（输出：{out.strip().splitlines()[:1]}）")
        elif READ_FAIL_MARK in out8:
            results.append(
                "coverage-reach: C15 「读得到但没有命令臂」也报了「读取失败」——两种原因又被折叠成一个")

        arc11 = os.path.join(tmp, "binary")
        os.makedirs(os.path.join(arc11, "src"), exist_ok=True)
        _write(os.path.join(arc11, "src", "bridge.rs"), bytes(range(256)))
        rc, out, _ = _run(exe, ["coverage-reach", arc11])
        if _crash_mark(out):
            results.append("coverage-reach: C11 归档是非 UTF-8 二进制时崩栈——应走 broken 分支并给出归因")
        elif rc == 0:
            results.append("coverage-reach: C11 归档是非 UTF-8 二进制时 exit=0，应与 broken 一致非零退出")
    except Exception as exc:
        results.append(f"coverage-reach: 数据来源行为探针无法执行（{exc!r}）")
    finally:
        if tmp:
            shutil.rmtree(_fixture_path(tmp), ignore_errors=True)
    return results


def check_ledger_behavior(exe):
    """C13/C14：同族 ledger-complete 的三态与不可读归档也要真跑核对。"""
    if not os.path.isfile(exe):
        return [f"工具壳不存在：{exe} —— C13/C14 无法执行"]
    results = []
    tmp = None
    try:
        tmp = tempfile.mkdtemp(prefix="crabpad-ledger-probe-", dir=_scratch())

        def run(arc=None, env_arc=None):
            args = ["ledger-complete"] + ([arc] if arc else [])
            return _run(exe, args, env_arc=env_arc)

        rc, out, err = run()
        if err:
            results.append(f"ledger-complete: C13 探针无法执行（{err}）")
        elif rc != 0:
            results.append(f"ledger-complete: C13 无参数且工作树无 bridge.rs 时退出 {rc}，应降级 exit=0")
        elif LEDGER_UNCHECKED_MARK not in out:
            results.append("ledger-complete: C13 降级态未明示「本次未做任何台账完整性校验」")

        for label, arc, env_arc in (
            ("argv", os.path.join(tmp, "does-not-exist"), None),
            ("env", None, os.path.join(tmp, "does-not-exist-either")),
        ):
            rc, out, err = run(arc, env_arc)
            if err:
                results.append(f"ledger-complete: C13（{label}）探针无法执行（{err}）")
            elif rc == 0:
                results.append(
                    f"ledger-complete: C13 显式指定（{label}）不存在的归档目录时 exit=0——"
                    "把「路径打错」混成「已归档到仓库外」的仓库事实降级放行")
            elif SKIP_LEDGER_MARK in out:
                results.append(
                    f"ledger-complete: C13 显式指定（{label}）的路径不可用，却仍走"
                    "「跳过：找不到旧宿主…」降级文案（那是未提供参数时的仓库事实）")

        arc = os.path.join(tmp, "broken")
        os.makedirs(os.path.join(arc, "src"), exist_ok=True)
        _write(os.path.join(arc, "src", "bridge.rs"), "pub fn unrelated() {}\n")
        rc, out, err = run(arc)
        if err:
            results.append(f"ledger-complete: C13 broken 探针无法执行（{err}）")
        elif rc == 0:
            results.append(
                "ledger-complete: C13 归档文件存在但提取不到 `enum Inbound` 时 exit=0——"
                "解析口径失效被当成降级放行")
        elif LEDGER_NO_VARIANT_MARK not in out:
            results.append("ledger-complete: C13 解析失败态未说明「提取不到 enum Inbound」")

        dir_arc = os.path.join(tmp, "dirbridge")
        os.makedirs(os.path.join(dir_arc, "src", "bridge.rs"), exist_ok=True)
        rc, out, err = run(dir_arc)
        if err:
            results.append(f"ledger-complete: C14 探针无法执行（{err}）")
        elif _crash_mark(out):
            results.append("ledger-complete: C14 归档里 `src/bridge.rs` 是目录时崩栈——应走 broken 归因")
        elif rc == 0:
            results.append("ledger-complete: C14 归档不可读时 exit=0，应与 broken 一致非零退出")
        elif READ_FAIL_MARK not in out:
            results.append(
                f"ledger-complete: C14 归档不可读时未说明读取失败原因（输出：{out.strip().splitlines()[:1]}）")
        elif READ_FAIL_MARK in run(arc)[1]:
            results.append(
                "ledger-complete: C14 「读得到但没有 enum Inbound」也报了「读取失败」——"
                "两种原因折叠会把「你给的是个目录」误导成「提取口径失效」")
    except Exception as exc:
        results.append(f"ledger-complete: C13 探针无法执行（{exc!r}）")
    finally:
        if tmp:
            shutil.rmtree(_fixture_path(tmp), ignore_errors=True)
    return results


def check_drift_gate_literal():
    """断言 D：保留历史上无法行为化的降级门控字面锁。"""
    src = os.path.join(ROOT, "crates", "crabpad-check", "src", "coverage.rs")
    if not os.path.isfile(src):
        return ["crates/crabpad-check/src/coverage.rs 不存在——D 的字面锁失去判据对象"]
    text = open(src, encoding="utf-8", errors="replace").read()
    if "if !degraded && cmds.len() != EXPECT_OLD" not in text:
        return [
            "coverage.rs: 老侧漂移比对未加 `!degraded` 门控——降级态下 cmds 取自新架构，"
            "两侧当时恰好都是 75，告警恒不触发（工具用自己的数自证自己）。"
            "此条保留字面判据：历史 C 族行为锁在这个变异体上看到的是同一份输出"]
    return []


def main():
    exe = tools_exe_path()
    ledger_problems = check_ledger_paths(exe)
    tools, guard_problems, notes = check_tool_guards()
    encoding_problems = check_output_is_utf8_strict(exe)
    reach_problems = check_reach_behavior(exe)
    ledger_cmd_problems = check_ledger_behavior(exe)
    drift_problems = check_drift_gate_literal()

    print("断言 A — 台账 §0 引用的工具路径可解析")
    if ledger_problems:
        for p in ledger_problems:
            print(f"  ✗ {p}")
    else:
        print(f"  ✓ §0 内每个工具引用都存在（工具壳 = {exe}）")

    print(f"断言 B — 本仓 tools 与 SDK ../crabkit/tools 下 {len(tools)} 个 python 工具的输出编码安全")
    for n in notes:
        print(f"  · {n}")
    for p in guard_problems:
        print(f"  ✗ {p}")

    print("断言 B′ — 工具壳输出可严格 UTF-8 解码（覆盖率/台账两条）")
    if encoding_problems:
        for p in encoding_problems:
            print(f"  ✗ {p}")
    else:
        print("  ✓ 中文文案以 UTF-8 字节写出并被严格解码（无 cp936 崩面，也无乱码喂匹配）")

    print("断言 C — 老分母三态可区分、降级不自证（真跑 crabpad-check.exe）")
    if reach_problems or ledger_cmd_problems:
        for p in reach_problems + ledger_cmd_problems:
            print(f"  ✗ {p}")
    else:
        print("  ✓ C6′ argv/env 双入口各取自己那份归档且 argv 优先 + C7 假归档分母=2"
              " + C8 解析失败非零并说明「存在但提取不到」 + C9 候选按 `fn parse_inbound` 挑"
              " + C10 真缺失降级 exit=0 并标「未校验」 + C11 非 UTF-8 二进制不崩栈"
              " + C12 显式路径不可用非零且不套「已归档」 + C13 同族 ledger-complete 三态"
              " + C14/C15 不可读归档归因「读取失败」且不与「读得到但无命令臂」折叠")

    print("断言 D — 无法行为化的门控保留字面锁")
    if drift_problems:
        for p in drift_problems:
            print(f"  ✗ {p}")
    else:
        print("  ✓ coverage.rs 的老侧漂移比对带 `!degraded` 门控（历史行为探针抓不住这条，理由见文件头 D）")

    problems = (ledger_problems + guard_problems + encoding_problems
                + reach_problems + ledger_cmd_problems + drift_problems)
    print()
    if problems:
        print(f"✗ 口径锁未通过：{len(problems)} 处问题")
        return 1
    print("✓ 口径锁通过：§0 引用可解析、工具输出读得出来、老分母三态不折叠")
    return 0


if __name__ == "__main__":
    sys.exit(main())
