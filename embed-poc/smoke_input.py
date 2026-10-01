# inject real input: click editor child -> expect Focused=true; send 'A' + unicode -> KeyboardInput/Char
import ctypes, time, subprocess, sys

u = ctypes.windll.user32
u.SetProcessDPIAware()

# find host top window -> enumerate child (winit "Window Class")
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
rc = (ctypes.c_long*4)()
u.GetWindowRect(child, ctypes.byref(rc))
cx, cy = (rc[0]+rc[2])//2, (rc[1]+rc[3])//2
print(f"child center screen = ({cx},{cy})")

# foreground host first so the click lands as a focus *change*
u.SetForegroundWindow(host)
time.sleep(0.5)

# click child center
u.SetCursorPos(cx, cy)
time.sleep(0.2)
u.mouse_event(0x0002, 0, 0, 0, 0)  # LEFTDOWN
u.mouse_event(0x0004, 0, 0, 0, 0)  # LEFTUP
time.sleep(0.8)
fg = u.GetForegroundWindow()
print("after click foreground == child:", fg == child)

# send 'A' via scan code, then unicode '中'
class KI(ctypes.Structure):
    _fields_ = [("wVk", ctypes.c_ushort), ("wScan", ctypes.c_ushort),
                ("dwFlags", ctypes.c_uint32), ("time", ctypes.c_uint32),
                ("dwExtraInfo", ctypes.c_size_t)]
class INPUT(ctypes.Structure):
    class U(ctypes.Union):
        _fields_ = [("ki", KI)]
    _anonymous_ = ("u",)
    _fields_ = [("type", ctypes.c_uint32), ("u", U)]

def key(scan, up=False):
    i = INPUT()
    i.type = 1  # INPUT_KEYBOARD
    i.ki = KI(0, scan, 4 if up else 0, 0, 0)  # KEYEVENTF_SCANCODE
    u.SendInput(1, ctypes.byref(i), ctypes.sizeof(INPUT))

def uni(ch, up=False):
    i = INPUT()
    i.type = 1
    i.ki = KI(ord(ch), 1 | (2 if up else 0), 0, 0)  # KEYEVENTF_UNICODE|KEYEVENTF_KEYUP
    u.SendInput(1, ctypes.byref(i), ctypes.sizeof(INPUT))

key(0x1E)   # 'A' down (scan)
key(0x1E, True)
time.sleep(0.3)
uni("中"); uni("中", True)
time.sleep(0.5)
u.PostMessageW(host, 0x0010, 0, 0)  # WM_CLOSE
print("done, WM_CLOSE sent")
