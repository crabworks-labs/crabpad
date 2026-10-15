#!/usr/bin/env python3
"""桥命令覆盖面台账：老架构入站命令 vs 新架构已实现者。

R8 交付物「逐一给出已对齐/未对齐/按设计不支持 + 证据」需要一份**可重复生成**的
口径，而不是手写散文。与 coverage-sheet.py（样式面）同法：

- 老架构权威面 = src/bridge.rs 的 `parse_inbound` 白名单臂（`"name" => Ok(Inbound::…)`）
- 新架构实现面 = gui/src/appshell.rs 的 `pump_bridge` 分派臂（`"name" => {…}`）

用法：python gui/tools/coverage-bridge.py [repoRoot]
"""
import os
import re
import sys

ROOT = sys.argv[1] if len(sys.argv) > 1 else os.path.dirname(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
)

OLD = os.path.join(ROOT, "src", "bridge.rs")
NEW_DIR = os.path.join(ROOT, "gui", "src")

ARM = re.compile(r'^\s*"([A-Za-z][A-Za-z0-9_]*)"\s*=>')
# 老桥用**分组臂**（`"searchInFiles" | "replaceInFiles" => {`），逐行首名正则会漏；
# 且 parse_inbound 区间内含子 match（如会议搜索模式），只按 `"x" =>` 抓会把非命令臂
# 算进来（首版 71 即此假数）。故老侧只认「臂行含 Ok(Inbound::」并取该行全部引号名。
QUOTED = re.compile(r'"([A-Za-z][A-Za-z0-9_]*)"')


def top_arm_names(lines):
    """顶层 match 臂的名字集合。

    三次踩坑后的正确口径（每次都被独立计数校正）：
    1. 逐行首名正则 → 漏分组臂（`"a" | "b" =>`）；
    2. 只认含 `Ok(Inbound::` 的行 → 漏**块臂**（`"fileSave" => {` 的 Ok 在后续行），
       36 是假数（真值 73）；
    3. 故按**臂缩进**取：顶层臂的缩进 = `"ready"` 臂的缩进（动态探测，防重排），
       同缩进的臂行取该行全部引号名（分组臂一次收全）。实测与
       `^ {8}"[A-Za-z]` 的独立行数 73 完全一致。
    """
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
    """取从 start_pat 命中行起、到下一个 stop_pat 命中行（不含）的区间。"""
    try:
        lines = open(path, encoding="utf-8").read().splitlines()
    except OSError as e:
        print(f"读不到 {path}: {e}")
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


def names(lines):
    got = []
    for ln in lines:
        m = ARM.match(ln)
        if m:
            n = m.group(1)
            if n not in got:
                got.append(n)
    return got


old = top_arm_names(region(OLD, r"fn parse_inbound", r"^\s*(pub )?fn "))
# 新架构：派发臂不在 pump_bridge 里（那只是出站泵），而在 `bridge_command`——
# 首版脚本按 pump_bridge 取区间，抓到的全是函数体语句（假 0%）。改为定位
# 含派发臂的那个函数。
new_lines, new_where = [], ""
for fn in sorted(os.listdir(NEW_DIR)):
    if not fn.endswith(".rs"):
        continue
    p = os.path.join(NEW_DIR, fn)
    src = open(p, encoding="utf-8", errors="replace").read()
    if "fn bridge_command" in src:
        new_lines = top_arm_names(region(p, r"fn bridge_command", r"^\s{0,4}(pub )?fn "))
        new_where = fn
        break
print(f"老架构入站命令（src/bridge.rs parse_inbound）: {len(old)}")
print(f"新架构已分派（gui/src/{new_where} bridge_command）: {len(new_lines)}")

done = [c for c in old if c in new_lines]
missing = [c for c in old if c not in new_lines]
extra = [c for c in new_lines if c not in old]
print(f"\n已实现 {len(done)} / {len(old)}  ({100.0*len(done)/max(1,len(old)):.1f}%)")
print(f"未实现 {len(missing)}")
if extra:
    print(f"新架构自有（老架构无，需逐一判是否对等）: {extra}")

DOMAINS = {
    "窗口/生命周期": ["ready", "windowMin", "windowMax", "windowClose", "windowDrag", "reload"],
    "文件": ["fileOpen", "fileSave", "fileSaveAs", "fileReopen", "fileReinterpret", "fileClose"],
    "编辑/大文件": ["readLines", "writeSlice", "readImage", "imagePaste", "searchFile", "searchFileExtract"],
    "查找替换": ["searchInFiles", "replaceInFiles", "searchCancel"],
    "设置/会话": ["settingsGet", "settingsPut", "sessionSave", "sessionLoad", "backupSave", "backupRead", "backupClear"],
    "工作区": ["workspaceList", "workspaceOpen", "workspaceEntries", "cacheInfo"],
    "插件": ["pluginList", "pluginSetEnabled", "pluginUninstall"],
    "格式化": ["formatTextReq"],
    "会议": ["meetingStart", "meetingPause", "meetingResume", "meetingStop", "meetingCancel",
             "meetingStatus", "meetingNotes", "meetingRecordOn", "meetingRecordOff",
             "meetingSummarize", "meetingList", "meetingOpen", "meetingSearch", "meetingDelete",
             "meetingRecoveryStatus", "meetingRecover", "meetingArchive", "meetingReveal",
             "meetingAudioMerge", "meetingSettingsGet", "meetingSettingsSet",
             "meetingProfilesGet", "meetingProfileSave", "meetingProfileDelete",
             "meetingTranslateSeg", "meetingRetrySeg", "meetingUpdateTranscript",
             "meetingStorageMigrate", "meetingExportDocx"],
    # 会议草稿族（A.20 口径）：与会议域同源缺口，单独列示以免混入「未归类」
    "会议草稿族": ["meetingCreateDraft", "meetingStartDraft", "meetingUpdateParticipants",
                   "meetingRename", "meetingModeOn", "meetingModeOff"],
}
print("\n按域：")
claimed = set()
for dom, cmds in DOMAINS.items():
    hit = [c for c in cmds if c in old]
    ok = [c for c in hit if c in new_lines]
    claimed.update(hit)
    flag = "✓" if hit and len(ok) == len(hit) else (" " if not hit else "·")
    print(f"  {flag} {dom:12s} {len(ok)}/{len(hit)}" + (f"  未实现: {' '.join(c for c in hit if c not in new_lines)}" if len(ok) != len(hit) else ""))
rest = [c for c in missing if c not in claimed]
if rest:
    print(f"\n未归类未实现 {len(rest)}: {' '.join(rest)}")
