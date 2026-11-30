"""图标生成器：SVG → 逐尺寸 PNG（Edge headless）→ ICO 封包。

为什么逐尺寸渲染而不是先渲 512 再缩：16/32/48 是任务栏与窗口的真实槽位，
等比缩小的圆角/描边在这些档上会糊；逐档独立光栅化保证小尺寸锐利
（与 assets/icons/README.md 记录的 Fluent v2 图标族同一手法）。

用法（在仓库根跑）：
  python packages/crabpad-sdk/crabpad/tools/generate/gen-icon.py --svg assets/crabpad-logo.svg \
      --ico assets/crabpad.ico --png-dir assets/icons --png-prefix crabpad \
      --sizes 16,32,48,64,128,256,512

判据（全在写入 ICO 之前）：
  ① 每档 PNG 必须读得出来且尺寸 == 目标尺寸；
  ② 画稿必须**满幅**（alpha>8 的包围盒贴住四边）——主图标 2026-10-24 起改为
     满幅底板：旧稿底板 240/256（四边各 8px 留白），任务栏上与邻座应用比
     整块小一圈（N2「任务栏图标偏小」的真因）；留白一旦回来这里直接 FAIL。
  ③ ICO 只收 ≤256 的档（格式上限），目录表按升序写。

依赖：Edge（系统自带）+ Python 3 标准库。离线 cargo 构建不依赖本脚本，
产物（*.png / *.ico）已随仓库提交。
"""

import argparse
import os
import re
import shutil
import struct
import subprocess
import sys
import zlib
from pathlib import Path

# cp936 控制台打印 ✓/✗ 会 UnicodeEncodeError（口径锁断言 B 的现场），统一按 UTF-8 输出
if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
if hasattr(sys.stderr, "reconfigure"):
    sys.stderr.reconfigure(encoding="utf-8", errors="replace")

EDGE_CANDIDATES = [
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
]


def find_edge() -> str:
    for p in EDGE_CANDIDATES:
        if os.path.isfile(p):
            return p
    exe = shutil.which("msedge")
    if exe:
        return exe
    sys.exit("✗ 找不到 msedge.exe（Edge 是系统自带；没有它就无法逐尺寸光栅化）")


def render(edge: str, svg: str, size: int, out_png: str, work_dir: str) -> None:
    """内联 SVG 到 HTML 再截图：`<img src=file.svg>` 在 Edge headless 里
    偶发不绘制（实测 16px 全透明），内联 <svg> 由文档解析器直接光栅化，稳定。"""
    html = os.path.abspath(os.path.join(work_dir, f"icon-{size}.html"))
    text = open(svg, encoding="utf-8").read()
    head_end = text.find(">")
    head = text[: head_end + 1]
    if 'width="' in head:
        head = re.sub(r'width="[^"]*"', f'width="{size}"', head, count=1)
    else:
        head = head[:-1] + f' width="{size}">'
    if 'height="' in head:
        head = re.sub(r'height="[^"]*"', f'height="{size}"', head, count=1)
    else:
        head = head[:-1] + f' height="{size}">'
    body = head + text[head_end + 1 :]
    with open(html, "w", encoding="utf-8") as f:
        f.write(
            "<!doctype html><meta charset=utf-8>"
            "<style>html,body{margin:0;padding:0;background:transparent;overflow:hidden}"
            "svg{display:block}</style>"
            + body
        )
    out = os.path.abspath(out_png)
    # 每次用新 profile：上一轮残留的 headless 进程会锁住同名目录，Edge 以 exit=21 拒绝启动
    prof = os.path.abspath(os.path.join(work_dir, f"profile-{os.getpid()}-{size}"))
    cmd = [
        edge,
        "--headless",
        "--disable-gpu",
        "--hide-scrollbars",
        "--no-first-run",
        "--no-default-browser-check",
        "--force-device-scale-factor=1",
        "--default-background-color=00000000",
        "--virtual-time-budget=800",
        f"--user-data-dir={prof}",
        f"--window-size={size},{size}",
        f"--screenshot={out}",
        "file:///" + html.replace("\\", "/"),
    ]
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0 or not os.path.isfile(out):
        sys.exit(f"✗ Edge 渲染 {size}px 失败（exit={res.returncode}）：{res.stderr.strip()[:400]}")


def decode_rgba(path: str):
    """只解 8bit RGBA（Edge 截图即此格式），返回 (w,h,pixels) 供满幅判据用。"""
    d = open(path, "rb").read()
    if d[:8] != b"\x89PNG\r\n\x1a\n":
        sys.exit(f"✗ {path} 不是 PNG")
    pos, idat, w, h, depth, ctype = 8, b"", 0, 0, 0, 0
    while pos < len(d):
        ln = struct.unpack_from(">I", d, pos)[0]
        typ = d[pos + 4 : pos + 8]
        body = d[pos + 8 : pos + 8 + ln]
        pos += 12 + ln
        if typ == b"IHDR":
            w, h, depth, ctype = struct.unpack_from(">IIBB", body, 0)
        elif typ == b"IDAT":
            idat += body
        elif typ == b"IEND":
            break
    if depth != 8 or ctype != 6:
        sys.exit(f"✗ {path} 不是 8bit RGBA（depth={depth} ctype={ctype}）")
    raw = zlib.decompress(idat)
    stride = w * 4
    out = bytearray()
    prev = bytearray(stride)
    i = 0
    for _ in range(h):
        f = raw[i]
        i += 1
        row = bytearray(raw[i : i + stride])
        i += stride
        if f == 1:
            for x in range(4, stride):
                row[x] = (row[x] + row[x - 4]) & 255
        elif f == 2:
            for x in range(stride):
                row[x] = (row[x] + prev[x]) & 255
        elif f == 3:
            for x in range(stride):
                a = row[x - 4] if x >= 4 else 0
                row[x] = (row[x] + ((a + prev[x]) >> 1)) & 255
        elif f == 4:
            for x in range(stride):
                a = row[x - 4] if x >= 4 else 0
                b = prev[x]
                c = prev[x - 4] if x >= 4 else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                row[x] = (row[x] + pr) & 255
        out += row
        prev = row
    return w, h, out


def alpha_bbox(w: int, h: int, px: bytearray):
    xs, ys = [], []
    for y in range(h):
        base = y * w * 4
        for x in range(w):
            if px[base + x * 4 + 3] > 8:
                xs.append(x)
                ys.append(y)
    if not xs:
        return None
    return min(xs), min(ys), max(xs) + 1, max(ys) + 1


def pack_ico(entries, out_ico: str) -> None:
    """entries = [(size, png_bytes)]，按 size 升序；ICO 目录 + 原始 PNG 负载。"""
    n = len(entries)
    header = struct.pack("<HHH", 0, 1, n)
    offset = 6 + 16 * n
    dirs = b""
    blobs = b""
    for size, blob in entries:
        dim = 0 if size >= 256 else size
        dirs += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)
        blobs += blob
    with open(out_ico, "wb") as f:
        f.write(header + dirs + blobs)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--svg", required=True)
    ap.add_argument("--ico", required=True)
    ap.add_argument("--png-dir", default="")
    ap.add_argument("--png-prefix", default="")
    ap.add_argument("--sizes", default="16,32,48,64,128,256")
    default_work_dir = Path(__file__).resolve().parents[3] / ".tmp" / "te" / "icon-gen"
    ap.add_argument("--work-dir", default=str(default_work_dir))
    args = ap.parse_args()

    sizes = [int(s) for s in args.sizes.split(",") if s.strip()]
    os.makedirs(args.work_dir, exist_ok=True)
    if args.png_dir:
        os.makedirs(args.png_dir, exist_ok=True)
    edge = find_edge()

    rendered = []
    for size in sizes:
        png = os.path.join(args.work_dir, f"icon-{size}.png")
        render(edge, args.svg, size, png, args.work_dir)
        w, h, px = decode_rgba(png)
        if (w, h) != (size, size):
            sys.exit(f"✗ {size}px 档实际渲染成 {w}x{h}（window-size 没生效）")
        bbox = alpha_bbox(w, h, px)
        if bbox is None:
            sys.exit(f"✗ {size}px 档全透明（画稿没渲染出来）")
        x0, y0, x1, y1 = bbox
        # 满幅判据：允许圆角档在内边留 1px 抗锯齿，但四边都必须贴住
        tol = 1 if size >= 32 else 0
        if x0 > tol or y0 > tol or (w - x1) > tol or (h - y1) > tol:
            sys.exit(
                f"✗ {size}px 档画稿未满幅：bbox=({x0},{y0},{x1},{y1}) —— "
                "画稿一旦退回留白边距，任务栏上会比邻座小一圈（N2）"
            )
        print(f"  {size:>3}px  满幅 bbox=({x0},{y0},{x1},{y1})")
        if args.png_dir and args.png_prefix:
            dst = os.path.join(args.png_dir, f"{args.png_prefix}-{size}.png")
            shutil.copyfile(png, dst)
        rendered.append((size, open(png, "rb").read()))

    ico_entries = [(s, b) for s, b in rendered if s <= 256]
    if not ico_entries:
        sys.exit("✗ 没有任何 ≤256 的档，无法封 ICO")
    pack_ico(ico_entries, args.ico)
    print(f"✓ {args.ico}（{len(ico_entries)} 档：" + "/".join(str(s) for s, _ in ico_entries) + "）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
