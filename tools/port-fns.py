"""把本行（e764f50）appshell 的指定函数**整块**移植进当前工作树版本。

块 = 紧贴在 `fn 名字` 上方的连续注释行（/// 或 //）+ 函数体（按花括号配平）。
两边都有的函数＝整体替换；只有本行有的＝插到锚点函数块之后。
"""
import re
import sys

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
if hasattr(sys.stderr, "reconfigure"):
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")

def find_block(lines, name):
    """返回 (start, end) 0-based 闭开区间；找不到返回 None。"""
    for i, l in enumerate(lines):
        if re.search(r'\bfn %s\s*(<|\()' % re.escape(name), l):
            start = i
            # 向上收注释（/// 或以 // 开头的整行/续行），遇到空行或代码行即停
            j = i - 1
            while j >= 0:
                s = lines[j].strip()
                if s.startswith('///') or s.startswith('//'):
                    j -= 1
                else:
                    break
            start = j + 1
            depth = 0
            started = False
            for k in range(i, len(lines)):
                depth += lines[k].count('{') - lines[k].count('}')
                if '{' in lines[k]:
                    started = True
                if started and depth == 0:
                    return (start, k + 1)
            return None
    return None


def read(path):
    return open(path, encoding='utf-8').read().split('\n')


def main(cur_path, ours_path, names, anchors):
    cur = read(cur_path)
    ours = read(ours_path)
    replaced, inserted = [], []
    for name in names:
        ob = find_block(ours, name)
        if ob is None:
            print(f"SKIP {name}: 本行没有这个函数")
            continue
        block = ours[ob[0]:ob[1]]
        cb = find_block(cur, name)
        if cb is not None:
            cur[cb[0]:cb[1]] = block
            replaced.append(name)
        else:
            cb_anchor = find_block(cur, anchors[name])
            if cb_anchor is None:
                print(f"SKIP {name}: 锚点 {anchors[name]} 也不在当前文件")
                continue
            cur[cb_anchor[1]:cb_anchor[1]] = [''] + block
            inserted.append(name)
    open(cur_path, 'w', encoding='utf-8', newline='\n').write('\n'.join(cur))
    print("replaced:", ', '.join(replaced))
    print("inserted:", ', '.join(inserted))


if __name__ == '__main__':
    NAMES = sys.argv[3].split(',')
    ANCHORS = {}
    for pair in sys.argv[4].split(','):
        if not pair:
            continue
        k, v = pair.split(':')
        ANCHORS[k] = v
    main(sys.argv[1], sys.argv[2], NAMES, ANCHORS)
