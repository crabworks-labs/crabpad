"""A.2 探针：CSS 规则表 vs 新引擎(sheet.rs) 覆盖对账。

口径（关键）：**不是**「CSS 里没有的 class」——那在老架构同样无样式，新架构一致即
parity。真正要找的是「**老 CSS 有规则、新引擎没实现**」的 class：那才是视觉不对齐。
"""
import json
import re
import collections
import os
import sys

# 同 coverage-bridge.py：控制台/管道默认 cp936 时本工具的中文输出会被 UTF-8 读取方
# 看成乱码（§0 要求「可复现」，输出得读得懂）；统一强制 UTF-8 输出。
if hasattr(sys.stdout, 'reconfigure'):
    sys.stdout.reconfigure(encoding='utf-8', errors='replace')

# 融合后（2026-10-19）：本文件在 <repo>/tools/vue-nativec/ 下——上溯三层即仓库根。
root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
sheet_path = os.path.join(root, 'src', 'vline', 'sheet.rs')
rep_path = os.path.join(root, 'target', 'native-styles.json')

sheet = open(sheet_path, encoding='utf-8').read()
reg = set(re.findall(r'(?:has|under)\("([A-Za-z0-9_\-]+)"\)', sheet))

rep = json.load(open(rep_path, encoding='utf-8'))
cls = collections.Counter()
for r in rep['rules']:
    for c in r.get('chain', []):
        for k in c.get('classes', []):
            cls[k] += 1

declared = set(cls)
missing = {c: n for c, n in cls.items() if c not in reg}
hit = declared & reg

print(f'sheet.rs 注册 class : {len(reg)}')
print(f'CSS 声明 class     : {len(declared)}')
print(f'已覆盖             : {len(hit)}')
print(f'未覆盖             : {len(missing)}')
print()
print('=== 老 CSS 有规则、新引擎未覆盖（按规则数排序，前 40）===')
for c, n in sorted(missing.items(), key=lambda kv: -kv[1])[:40]:
    print(f'  {c:<30} rules={n}')

# 归属：这些 class 出现在哪些组件里 —— 区分「当前在渲染的 chrome 缺样式（真缺陷）」
# 与「组件尚未迁移（不是缺陷）」
src_dir = os.path.join(root, 'ui', 'src')
files = []
for dirpath, _dirs, names in os.walk(src_dir):
    for nm in names:
        if nm.endswith(('.vue', '.ts')):
            files.append(os.path.join(dirpath, nm))
text = {}
for f in files:
    try:
        text[f] = open(f, encoding='utf-8').read()
    except OSError:
        pass

def owners(c):
    pat = re.compile(r'["\'\s]' + re.escape(c) + r'["\'\s]')
    out = []
    for f, t in text.items():
        if pat.search(t):
            out.append(os.path.basename(f))
    return sorted(set(out))

print()
print('=== 前 25 个缺口 class 的归属组件 ===')
for c, n in sorted(missing.items(), key=lambda kv: -kv[1])[:25]:
    print(f'  {c:<26} rules={n:<3} <- {", ".join(owners(c)[:4])}')
