# resize host -> expect WM_SIZE sync log + child rect follows
import ctypes, time, sys, subprocess

u = ctypes.windll.user32
u.SetProcessDPIAware()

host = u.FindWindowW(None, "embed-poc host")
if not host:
    print("FAIL: host not found"); sys.exit(1)
children = []
@ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)
def cb(h, l):
    children.append(h); return True
u.EnumChildWindows(host, cb, None)
if not children:
    print("FAIL: no child"); sys.exit(1)
child = children[0]

def crect(h):
    rc = (ctypes.c_long*4)()
    u.GetWindowRect(h, rc)
    return rc[2]-rc[0], rc[3]-rc[1]

print("before: host", crect(host), "child", crect(child))
# 外框 1200x800（SWP_NOMOVE=0x2 | SWP_NOZORDER=0x4）
u.SetWindowPos(host, None, 0, 0, 1200, 800, 0x0002 | 0x0004)
time.sleep(1.2)
hw, hh = crect(host)
cw, chh = crect(child)
print("after : host", (hw, hh), "child", (cw, chh))
# 客户区 1184x761 → 期望子窗 1184 x 661
ok = abs(cw - 1184) <= 2 and abs(chh - 661) <= 2
print("RESIZE_SYNC:", "PASS" if ok else "FAIL")
u.PostMessageW(host, 0x0010, 0, 0)
