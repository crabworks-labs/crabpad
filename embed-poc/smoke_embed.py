# embed-poc smoke: find host window -> foreground -> screenshot -> WM_CLOSE
# PowerShell P/Invoke FindWindowW 在本机不可靠（原因未深究），改 Python ctypes。
import ctypes, time, sys
from ctypes import wintypes

u = ctypes.windll.user32
g = ctypes.windll.gdi32

u.SetProcessDPIAware()  # 截图与窗口 rect 同坐标系

h = u.FindWindowW(None, "embed-poc host")
if not h:
    print("SHOT_FAIL: window not found")
    sys.exit(1)
print("hwnd =", h)

u.SetForegroundWindow(h)
time.sleep(0.8)

class RECT(ctypes.Structure):
    _fields_ = [("l", ctypes.c_long), ("t", ctypes.c_long),
                ("r", ctypes.c_long), ("b", ctypes.c_long)]
rc = RECT()
u.GetWindowRect(h, ctypes.byref(rc))
w, ht = rc.r - rc.l, rc.b - rc.t
print("rect =", w, "x", ht)

hdc = u.GetDC(0)
mdc = g.CreateCompatibleDC(hdc)
bmp = g.CreateCompatibleBitmap(hdc, w, ht)
g.SelectObject(mdc, bmp)
# PrintWindow 直抓窗口自身内容（PW_RENDERFULLCONTENT=2 抓 GPU 合成内容，不经屏幕）；
# 失败再退 BitBlt 屏幕
ok = u.PrintWindow(h, mdc, 2)
print("PrintWindow =", ok)
if not ok:
    u.SetForegroundWindow(h)
    time.sleep(0.5)
    g.BitBlt(mdc, 0, 0, w, ht, hdc, rc.l, rc.t, 0x00CC0020)  # SRCCOPY

# BMP 头 + GetDIBits 取像素，交 PIL 存 PNG
class BMIH(ctypes.Structure):
    _fields_ = [("biSize", ctypes.c_uint32), ("biWidth", ctypes.c_int32),
                ("biHeight", ctypes.c_int32), ("biPlanes", ctypes.c_uint16),
                ("biBitCount", ctypes.c_uint16), ("biCompression", ctypes.c_uint32),
                ("biSizeImage", ctypes.c_uint32), ("biXPelsPerMeter", ctypes.c_int32),
                ("biYPelsPerMeter", ctypes.c_int32), ("biClrUsed", ctypes.c_uint32),
                ("biClrImportant", ctypes.c_uint32)]
bmi = BMIH()
bmi.biSize = ctypes.sizeof(BMIH)
bmi.biWidth = w
bmi.biHeight = -ht  # top-down
bmi.biPlanes = 1
bmi.biBitCount = 32
bmi.biCompression = 0  # BI_RGB
buf = ctypes.create_string_buffer(w * ht * 4)
g.GetDIBits(mdc, bmp, 0, ht, buf, ctypes.byref(bmi), 0)  # DIB_RGB_COLORS

# 手写 PNG 编码（本机 PIL 的 C 扩展损坏，_imaging 导入失败——复用 M5 时期的做法）：
# BGRA 像素 → 每行前置 filter 0 字节 → zlib → IHDR/IDAT/IEND
import struct, zlib

def png_chunk(tag, data):
    return (struct.pack(">I", len(data)) + tag + data +
            struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF))

raw = bytearray()
stride = w * 4
px = buf.raw
for y in range(ht):
    raw.append(0)  # filter type 0 (None)
    row = y * stride
    # BGRA → RGBA
    for i in range(row, row + stride, 4):
        raw.append(px[i + 2])  # R
        raw.append(px[i + 1])  # G
        raw.append(px[i])      # B
        raw.append(px[i + 3])  # A
ihdr = struct.pack(">IIBBBBB", w, ht, 8, 6, 0, 0, 0)  # 8bit RGBA
png = (b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", ihdr) +
       png_chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + png_chunk(b"IEND", b""))
import pathlib
pathlib.Path("shot.png").write_bytes(png)
print("SHOT_OK", w, "x", ht, "-> shot.png")

# 优雅退出：WM_CLOSE(0x10) -> 宿主 WM_DESTROY -> 子窗 WM_CLOSE -> winit exit -> join
u.SendMessageW(h, 0x0010, 0, 0)
print("WM_CLOSE sent")
