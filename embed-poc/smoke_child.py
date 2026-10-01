# capture editor child window: enumerate host children -> PrintWindow each -> save
import ctypes, time, sys, struct, zlib

u = ctypes.windll.user32
g = ctypes.windll.gdi32
u.SetProcessDPIAware()

class RECT(ctypes.Structure):
    _fields_ = [("l", ctypes.c_long), ("t", ctypes.c_long),
                ("r", ctypes.c_long), ("b", ctypes.c_long)]

WNDENUMPROC = ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)
children = []
host = u.FindWindowW(None, "embed-poc host")
if not host:
    print("FAIL: host window not found")
    sys.exit(1)

@WNDENUMPROC
def on_child(h, l):
    children.append(h)
    return True

u.EnumChildWindows(host, on_child, None)
print("children:", len(children))

class BMIH(ctypes.Structure):
    _fields_ = [("biSize", ctypes.c_uint32), ("biWidth", ctypes.c_int32),
                ("biHeight", ctypes.c_int32), ("biPlanes", ctypes.c_uint16),
                ("biBitCount", ctypes.c_uint16), ("biCompression", ctypes.c_uint32),
                ("biSizeImage", ctypes.c_uint32), ("biXPelsPerMeter", ctypes.c_int32),
                ("biYPelsPerMeter", ctypes.c_int32), ("biClrUsed", ctypes.c_uint32),
                ("biClrImportant", ctypes.c_uint32)]

def grab(hwnd):
    # 输出文件名固定（脚本目录内字面量，无路径拼接、无变量路径）
    rc = RECT()
    u.GetWindowRect(hwnd, ctypes.byref(rc))
    w, ht = rc.r - rc.l, rc.b - rc.t
    if w <= 0 or ht <= 0:
        print(f"hwnd {hwnd}: empty rect {w}x{ht}")
        return False
    # 屏幕合成抓取（BitBlt from screen DC）——PrintWindow 抓不到 Vulkan swapchain 内容
    u.SetForegroundWindow(host)
    time.sleep(0.4)
    g.BitBlt(mdc, 0, 0, w, ht, hdc, rc.l, rc.t, 0x00CC0020)  # SRCCOPY
    bmi = BMIH()
    bmi.biSize = ctypes.sizeof(BMIH); bmi.biWidth = w; bmi.biHeight = -ht
    bmi.biPlanes = 1; bmi.biBitCount = 32; bmi.biCompression = 0
    buf = ctypes.create_string_buffer(w * ht * 4)
    g.GetDIBits(mdc, bmp, 0, ht, buf, ctypes.byref(bmi), 0)
    raw = bytearray(); stride = w * 4; px = buf.raw
    for y in range(ht):
        raw.append(0)
        row = y * stride
        for i in range(row, row + stride, 4):
            raw.append(px[i + 2]); raw.append(px[i + 1]); raw.append(px[i]); raw.append(px[i + 3])
    def chunk(tag, data):
        return (struct.pack(">I", len(data)) + tag + data +
                struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF))
    png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, ht, 8, 6, 0, 0, 0)) +
           chunk(b"IDAT", zlib.compress(bytes(raw), 6)) + chunk(b"IEND", b""))
    import pathlib
    pathlib.Path("child0.png").write_bytes(png)
    # 采样中心 5x5 像素颜色，判「渲染了什么」
    cx, cy = w // 2, ht // 2
    off = (cy * w + cx) * 4
    p = px[off:off + 4]
    print(f"hwnd {hwnd} {w}x{ht} center=BGRA({p[0]},{p[1]},{p[2]},{p[3]}) -> child0.png")
    return True

hdc = u.GetDC(0); mdc = g.CreateCompatibleDC(hdc)
bmp = g.CreateCompatibleBitmap(hdc, 2000, 1200)
g.SelectObject(mdc, bmp)

for i, h in enumerate(children):
    cls = ctypes.create_unicode_buffer(64)
    u.GetClassNameW(h, cls, 64)
    rc = RECT(); u.GetWindowRect(h, ctypes.byref(rc))
    print(f"child[{i}] hwnd={h} class={cls.value} rect=({rc.l},{rc.t},{rc.r},{rc.b})")
    grab(h)

u.SendMessageW(host, 0x0010, 0, 0)
print("WM_CLOSE sent")
