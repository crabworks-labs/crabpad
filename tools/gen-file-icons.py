# CrabPad 图标生成器
# 产物：
#   assets/crabpad-{txt,log,sql,md,json}.ico   文件类型关联图标（六尺寸）
#   assets/crabpad.ico                          主图标（六尺寸）
#   assets/icons/crabpad-{16..512}.png          主图标多尺寸 PNG（构建期随 dist 内嵌）
# 渲染：Edge headless 截图（Chromium SVG 引擎、透明背景），逐尺寸独立渲染保证 16px 锐利；
#       封包：Pillow ICO（Vista+ PNG 压缩帧）
# 依赖：系统 Edge + Python 3 + Pillow（一次性工具，不参与 cargo 构建；产物入库）
import io
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
SVG_DIR = ROOT / "assets" / "icons"
ASSETS = ROOT / "assets"
SIZES = (16, 32, 48, 64, 128, 256)
PNG_SIZES = (16, 32, 48, 64, 128, 256, 512)
TYPES = ("txt", "log", "sql", "md", "json", "jsonc", "xml", "svg")
# 主图标源（viewBox 256）：ASSETS/crabpad-logo.svg
LOGO = ASSETS / "crabpad-logo.svg"

EDGE_CANDIDATES = (
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
)

HTML = (
    "<!DOCTYPE html><html><head><style>html,body{{margin:0;padding:0;overflow:hidden}}"
    "</style></head><body>{svg}</body></html>"
)
SIZED_SVG = '<svg width="{n}" height="{n}" '


def edge_path() -> str:
    for p in EDGE_CANDIDATES:
        if Path(p).is_file():
            return p
    raise SystemExit("未找到 msedge.exe（Edge 浏览器）")


def render_png(edge: str, svg_text: str, n: int) -> Image.Image:
    svg = svg_text.replace("<svg ", SIZED_SVG.format(n=n), 1)
    html = HTML.format(svg=svg)
    with tempfile.TemporaryDirectory() as td:
        page = Path(td) / "i.html"
        page.write_text(html, encoding="utf-8")
        out = Path(td) / "o.png"
        subprocess.run(
            [
                edge, "--headless", "--disable-gpu",
                "--default-background-color=00000000",
                f"--screenshot={out}", f"--window-size={n},{n}",
                page.as_uri(),
            ],
            check=True, capture_output=True, timeout=30,
        )
        data = out.read_bytes()
    im = Image.open(io.BytesIO(data))
    if im.size != (n, n) or im.mode != "RGBA":
        raise SystemExit(f"渲染异常: 预期 {n}x{n} RGBA，实际 {im.size} {im.mode}")
    if im.getextrema()[3][0] == 255 and im.getextrema()[3][1] == 0:
        raise SystemExit("渲染结果全透明")
    return im


def save_ico(frames: list[Image.Image], dst: Path) -> None:
    # 主图 = 最大帧；append 挂其余；sizes 显式列出全部目标尺寸，
    # 既命中独立渲染帧（16px 线条锐利），又抑制 Pillow 默认 24px 缩放帧
    frames[-1].save(
        dst, format="ICO", append_images=frames[:-1],
        sizes=[(s, s) for s in SIZES],
    )
    print(f"{dst.name}: {dst.stat().st_size} bytes ({'x'.join(str(s) for s in SIZES)})")


def main() -> None:
    edge = edge_path()

    # 1) 文件类型图标
    for t in TYPES:
        src = (SVG_DIR / f"{t}.svg").read_text(encoding="utf-8")
        frames = [render_png(edge, src, n) for n in SIZES]  # 升序，最大帧作主图
        save_ico(frames, ASSETS / f"crabpad-{t}.ico")

    # 2) 主图标 ICO
    src = LOGO.read_text(encoding="utf-8")
    frames = [render_png(edge, src, n) for n in SIZES]
    save_ico(frames, ASSETS / "crabpad.ico")

    # 3) 主图标多尺寸 PNG（256 面向 ui 内嵌/关于页，512 备高分场景）
    for n in PNG_SIZES:
        im = render_png(edge, src, n)
        dst = SVG_DIR / f"crabpad-{n}.png"
        im.save(dst)
        print(f"{dst.name}: {dst.stat().st_size} bytes")


if __name__ == "__main__":
    main()
