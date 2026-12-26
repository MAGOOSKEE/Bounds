"""Record the looping demonstration GIFs of Bounds (assets/demos/*.gif) from the real screen.

Use a virtual machine, or a PC that nobody is using: it films the screen itself, changes the wallpaper while
it runs, and in some scenes moves the real mouse and puts files on the desktop (it takes them away again).
Quit Bounds and close other windows first. Each scene runs its own copy of Bounds with its own data folder.

    python scripts/record_demos.py <bounds.exe> [--wallpaper PICTURE] [--files FOLDER] [scene ...]

--wallpaper  a picture shown behind every scene (each part of the screen always shows the same portion of it)
--files      a folder with Apps, Documents, Home, Music, Photos, School, Videos and Work in it, for bounds to show
             (default: a plain set is made)
Scenes: see SCENES at the end (default: all). Some also leave a still in docs/images.
"""
import ctypes
import atexit
import math
import os
import shutil
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes as W

from PIL import Image, ImageChops, ImageDraw, ImageFont

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32")
user32.FindWindowW.restype = W.HWND
user32.FindWindowExW.restype = W.HWND
user32.GetDC.restype = W.HDC
user32.SendMessageW.restype = ctypes.c_ssize_t
user32.SendMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
user32.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
user32.PrintWindow.argtypes = [W.HWND, W.HDC, W.UINT]
user32.GetDpiForWindow.argtypes = [W.HWND]
user32.ReleaseDC.argtypes = [W.HWND, W.HDC]
user32.GetWindowRect.argtypes = [W.HWND, ctypes.c_void_p]
user32.GetClassNameW.argtypes = [W.HWND, W.LPWSTR, ctypes.c_int]
user32.GetWindowThreadProcessId.argtypes = [W.HWND, ctypes.c_void_p]
user32.IsWindowVisible.argtypes = [W.HWND]
user32.FindWindowExW.argtypes = [W.HWND, W.HWND, W.LPCWSTR, W.LPCWSTR]
user32.EnumChildWindows.argtypes = [W.HWND, ctypes.c_void_p, W.LPARAM]
user32.GetMenuItemCount.argtypes = [W.HMENU]
user32.GetMenuStringW.argtypes = [W.HMENU, W.UINT, W.LPWSTR, ctypes.c_int, W.UINT]
user32.GetMenuItemRect.argtypes = [W.HWND, W.HMENU, W.UINT, ctypes.c_void_p]
user32.MenuItemFromPoint.argtypes = [W.HWND, W.HMENU, W.POINT]
gdi32.CreateCompatibleDC.restype = W.HDC
gdi32.CreateCompatibleDC.argtypes = [W.HDC]
gdi32.CreateDIBSection.argtypes = [W.HDC, ctypes.c_void_p, W.UINT, ctypes.c_void_p, W.HANDLE, W.DWORD]
gdi32.CreateDIBSection.restype = W.HBITMAP
gdi32.SelectObject.restype = W.HGDIOBJ
gdi32.SelectObject.argtypes = [W.HDC, W.HGDIOBJ]
gdi32.DeleteObject.argtypes = [W.HGDIOBJ]
gdi32.DeleteDC.argtypes = [W.HDC]
gdi32.BitBlt.argtypes = [W.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, W.HDC, ctypes.c_int, ctypes.c_int, W.DWORD]
user32.SystemParametersInfoW.argtypes = [W.UINT, W.UINT, ctypes.c_void_p, W.UINT]
user32.SetWindowPos.argtypes = [W.HWND, W.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, W.UINT]

WM_APP = 0x8000
WM_BAND_START, WM_BAND_END = WM_APP + 5, WM_APP + 7
WM_QUICKHIDE = WM_APP + 9
WM_COMMANDS = WM_APP + 40
WM_DEMO_CURSOR = WM_APP + 50
WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK = 0x200, 0x201, 0x202, 0x203
WM_CHAR, WM_KEYDOWN = 0x102, 0x100
WM_MOUSELEAVE, WM_RBUTTONUP = 0x2A3, 0x205
WM_CLOSE = 0x10
SRCCOPY = 0x00CC0020

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "assets", "demos")
STILLS = os.path.join(ROOT, "docs", "images")
REGION_W, REGION_H = 800, 450
FPS = 25
OPTIONS = {"wallpaper": None, "files": None}
# Scenes are written for a 960 x 540 area; positions and sizes scale to the real one.
K = REGION_W / 960
# Ordered (Bayer) dithering: smooth gradients that stay still from frame to frame, so the GIF
# stays small and does not shimmer.
DITHER = 4


def bayer_noise(w, h):
    m = [[0, 32, 8, 40, 2, 34, 10, 42], [48, 16, 56, 24, 50, 18, 58, 26], [12, 44, 4, 36, 14, 46, 6, 38], [60, 28, 52, 20, 62, 30, 54, 22],
         [3, 35, 11, 43, 1, 33, 9, 41], [51, 19, 59, 27, 49, 17, 57, 25], [15, 47, 7, 39, 13, 45, 5, 37], [63, 31, 55, 23, 61, 29, 53, 21]]
    tile = Image.new("L", (8, 8))
    tile.putdata([int(128 + (m[y][x] / 63.0 - 0.5) * 2 * DITHER) for y in range(8) for x in range(8)])
    big = Image.new("L", (w, h))
    for y in range(0, h, 8):
        for x in range(0, w, 8):
            big.paste(tile, (x, y))
    return Image.merge("RGB", (big, big, big))


def lexend(size, weight=600):
    font = ImageFont.truetype(os.path.join(ROOT, "assets", "fonts", "Lexend-VariableFont_wght.ttf"), size)
    try:
        font.set_variation_by_axes([weight])
    except Exception:
        pass
    return font


def version():
    for line in open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8"):
        if line.startswith("version"):
            return line.split('"')[1]


def pack(x, y):
    return ((int(y) & 0xFFFF) << 16) | (int(x) & 0xFFFF)


class RECT(ctypes.Structure):
    _fields_ = [("left", W.LONG), ("top", W.LONG), ("right", W.LONG), ("bottom", W.LONG)]


def window_rect(h):
    r = RECT()
    user32.GetWindowRect(h, ctypes.byref(r))
    return r.left, r.top, r.right, r.bottom


EnumProc = ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)


def class_of(h):
    b = ctypes.create_unicode_buffer(64)
    user32.GetClassNameW(h, b, 64)
    return b.value


def pid_of(h):
    p = W.DWORD()
    user32.GetWindowThreadProcessId(h, ctypes.byref(p))
    return p.value


def windows_of(pid, cls, parent=None):
    """Windows of one process and class: top-level, or children of `parent`."""
    found = []

    def cb(h, _):
        if pid_of(h) == pid and class_of(h) == cls:
            found.append(h)
        return True

    if parent:
        user32.EnumChildWindows(parent, EnumProc(cb), 0)
    else:
        user32.EnumWindows(EnumProc(cb), 0)
    return found


class BITMAPINFOHEADER(ctypes.Structure):
    _fields_ = [("biSize", W.DWORD), ("biWidth", W.LONG), ("biHeight", W.LONG), ("biPlanes", W.WORD), ("biBitCount", W.WORD),
                ("biCompression", W.DWORD), ("biSizeImage", W.DWORD), ("biXPelsPerMeter", W.LONG), ("biYPelsPerMeter", W.LONG),
                ("biClrUsed", W.DWORD), ("biClrImportant", W.DWORD)]


def print_window(h, w, hgt):
    """A window's content as Windows draws it (full content, so DirectComposition is included)."""
    screen = user32.GetDC(None)
    dc = gdi32.CreateCompatibleDC(screen)
    bi = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), w, -hgt, 1, 32, 0, 0, 0, 0, 0, 0)
    bits = ctypes.c_void_p()
    bmp = gdi32.CreateDIBSection(screen, ctypes.byref(bi), 0, ctypes.byref(bits), None, 0)
    old = gdi32.SelectObject(dc, bmp)
    user32.PrintWindow(h, dc, 2)
    gdi32.GdiFlush()
    buf = ctypes.string_at(bits, w * hgt * 4)
    gdi32.SelectObject(dc, old)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(dc)
    user32.ReleaseDC(None, screen)
    return Image.frombuffer("RGBA", (w, hgt), buf, "raw", "BGRA", 0, 1).convert("RGB")


def grab_screen(x, y, w, h):
    """A part of the screen, as it is shown (without the mouse pointer)."""
    screen = user32.GetDC(None)
    dc = gdi32.CreateCompatibleDC(screen)
    bi = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), w, -h, 1, 32, 0, 0, 0, 0, 0, 0)
    bits = ctypes.c_void_p()
    bmp = gdi32.CreateDIBSection(screen, ctypes.byref(bi), 0, ctypes.byref(bits), None, 0)
    old = gdi32.SelectObject(dc, bmp)
    gdi32.BitBlt(dc, 0, 0, w, h, screen, x, y, SRCCOPY)
    gdi32.GdiFlush()
    buf = ctypes.string_at(bits, w * h * 4)
    gdi32.SelectObject(dc, old)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(dc)
    user32.ReleaseDC(None, screen)
    return Image.frombuffer("RGB", (w, h), buf, "raw", "BGRX", 0, 1)


def on_screen(im, sw, sh):
    """The picture as Windows fills a screen with it: a third of what is too much goes at the top (or left)."""
    k = max(sw / im.width, sh / im.height)
    x, y = (im.width - sw / k) / 3, (im.height - sh / k) / 3
    return k, x, y


class Wallpaper:
    """The chosen picture as wallpaper while filming; the old one comes back at the end."""
    was, now, made = None, None, []

    @classmethod
    def show(cls, region, at):
        if not OPTIONS["wallpaper"] or cls.now == region:
            return
        if cls.was is None:
            b = ctypes.create_unicode_buffer(600)
            user32.SystemParametersInfoW(0x73, 600, b, 0)  # SPI_GETDESKWALLPAPER
            cls.was = b.value
            atexit.register(cls.back)
        sw, sh = user32.GetSystemMetrics(0), user32.GetSystemMetrics(1)
        src = Image.open(OPTIONS["wallpaper"]).convert("RGB")
        k, x, y = on_screen(src, sw, sh)
        whole = src.resize((sw, sh), Image.LANCZOS, box=(x, y, x + sw / k, y + sh / k))
        # The filmed part always shows the same portion, whatever this screen's size: the right side of the
        # picture on a 2560 x 1440 screen, at the height where the scene plays.
        k, x, y = on_screen(src, 2560, 1440)
        x, y = x + 1720 / k, y + {"top": 0, "bottom": 1440 - REGION_H}.get(at, 80) / k
        whole.paste(src.resize((REGION_W, REGION_H), Image.LANCZOS, box=(x, y, x + REGION_W / k, y + REGION_H / k)), region)
        path = os.path.join(tempfile.gettempdir(), f"bounds-demo-wall-{region[0]}-{region[1]}.bmp")
        whole.save(path)
        cls.made.append(path)
        user32.SystemParametersInfoW(20, 0, ctypes.create_unicode_buffer(path), 2)  # SPI_SETDESKWALLPAPER
        cls.now = region
        time.sleep(2.5)  # Explorer fades to it

    @classmethod
    def back(cls):
        user32.SystemParametersInfoW(20, 0, ctypes.create_unicode_buffer(cls.was), 2)
        for p in cls.made:
            if os.path.exists(p):
                os.remove(p)


# The standard Windows arrow, white with a black edge.
ARROW = [(0, 0), (0, 17), (4, 13), (7, 20), (10, 19), (7, 12), (12, 12)]


def pointer(scale=1.0):
    """The arrow as a picture (drawn large, then made smaller, so its edges are smooth); its tip is at 1, 1."""
    k, big = 1.25 * scale, 8
    w, h = int(14 * k) + 4, int(22 * k) + 4
    im = Image.new("L", (w * big, h * big), 0)
    pts = [((1 + x * k) * big, (1 + y * k) * big) for x, y in ARROW]
    d = ImageDraw.Draw(im)
    d.polygon(pts, fill=255)
    d.line(pts + pts[:2], fill=255, width=int(1.1 * k * big), joint="curve")
    fill = Image.new("L", im.size, 0)
    f = ImageDraw.Draw(fill)
    f.polygon(pts, fill=255)
    f.line(pts + pts[:2], fill=0, width=int(1.0 * k * big), joint="curve")
    size = (w, h)
    edge, fill = im.resize(size, Image.LANCZOS), fill.resize(size, Image.LANCZOS)
    out = Image.new("RGBA", size, (0, 0, 0, 0))
    out.paste((0, 0, 0, 255), (0, 0), edge)
    white = Image.new("RGBA", size, (255, 255, 255, 0))
    white.putalpha(fill)
    out.alpha_composite(white)
    return out


class Demo:
    """One recording: a Bounds copy, a desktop region, a virtual pointer and the frames."""

    real = False  # the real mouse and the real desktop (see Real)

    def __init__(self, exe, name, bounds_ini, settings="", test=False, at="middle", quick=False):
        self.exe, self.name = exe, name
        # test: pointer hover stays until a "left" message (no leave tracking); at: which part of the screen to
        # film (middle, bottom with the taskbar, top, corner); quick: write the quick-colour themes first.
        self.test, self.at, self.quick = test, at, quick
        self.label, self.over = None, None
        self.desk = user32.FindWindowW("Progman", None)
        self.data = tempfile.mkdtemp(prefix="bounds-demo-")
        os.makedirs(os.path.join(self.data, "Bounds"), exist_ok=True)
        self.files = OPTIONS["files"] or os.path.join(self.data, "files")
        if not OPTIONS["files"]:
            make_files(self.files)
        self.settings = f"intro_shown=1\nwelcomed=1\nseen_version={version()}\nfirst_snapshot=1\nhide_mode=0\nsnap=1\nreveal_hover=1\nroll_ms=300\n" + settings
        self.bounds_ini = bounds_ini
        self.frames, self.cursor, self.pressed, self.marquee, self.rings = [], None, False, None, []
        self.next_shot = 0.0
        # Large captions faded in over a rectangle of the scene: (text, box, start time, cover colour from).
        self.captions = []
        self.proc = None
        self.dpi = 96

    # -- set-up
    def start(self):
        self.region = self.pick_region()
        Wallpaper.show(self.region, self.at)
        user32.SetCursorPos(user32.GetSystemMetrics(0) - 3, user32.GetSystemMetrics(1) // 2)  # out of the picture
        self.prepare()
        rx, ry = self.region
        ini = self.bounds_ini.replace("{files}", self.files)
        # Bound positions in the scene files are relative to the region.
        lines = []
        for line in ini.splitlines():
            k, _, v = line.partition("=")
            if k == "x":
                line = f"x={int(int(v) * K) + rx}"
            elif k == "y":
                line = f"y={int(int(v) * K) + ry}"
            elif k in ("w", "h"):
                line = f"{k}={int(int(v) * K)}"
            lines.append(line)
        open(os.path.join(self.data, "Bounds", "bounds.ini"), "w").write("\n".join(lines) + "\n")
        open(os.path.join(self.data, "Bounds", "settings.ini"), "w").write(self.settings)
        env = self.env = dict(os.environ, APPDATA=self.data)
        if not self.real:
            env.update(BOUNDS_MULTI="1", BOUNDS_DEMO="1")
        if self.test or self.real:
            env["BOUNDS_TEST"] = "1"
        if self.quick:
            subprocess.run([self.exe, "--make-quick-themes"], env=env)
        if getattr(self, "no_hint", False):
            env["BOUNDS_DEMO_NOHINT"] = "1"
        env.pop("BOUNDS_TEST_PARENT", None)
        self.proc = subprocess.Popen([self.exe], env=env)
        for _ in range(60):
            time.sleep(0.1)
            c = windows_of(self.proc.pid, "BoundsCtl")
            if c and windows_of(self.proc.pid, "BoundsPanel", self.desk) or (c and "[bound" not in ini):
                break
        self.ctl = windows_of(self.proc.pid, "BoundsCtl")[0]
        time.sleep(0.8)
        panels = self.panels()
        if panels:
            self.dpi = user32.GetDpiForWindow(panels[0]) or 96
        self.move(rx + REGION_W - 80, ry + REGION_H - 60)

    def prepare(self):
        pass

    def pick_region(self):
        sw, sh = user32.GetSystemMetrics(0), user32.GetSystemMetrics(1)
        x, y = (sw - REGION_W) // 2, (sh - REGION_H) // 2
        return {"middle": (x, y), "bottom": (x, sh - REGION_H), "top": (x, 0), "corner": (0, 0)}[self.at]

    def stop(self):
        if self.proc:
            self.proc.kill()
            self.proc.wait()
            self.proc = None
        shutil.rmtree(self.data, ignore_errors=True)

    # -- helpers
    def panels(self):
        return windows_of(self.proc.pid, "BoundsPanel", self.desk)

    def panel_at(self, x, y):
        for h in self.panels():
            l, t, r, b = window_rect(h)
            if l <= x < r and t <= y < b:
                return h
        return None

    def p(self, x, y):
        """A point in the scene's 960 x 540 layout, on the screen."""
        return (self.region[0] + int(x * K), self.region[1] + int(y * K))

    def s(self, v):
        return v * self.dpi / 96

    def send_cmd(self, line):
        with open(os.path.join(self.data, "Bounds", "commands.txt"), "a") as f:
            f.write(line + "\n")
        user32.PostMessageW(self.ctl, WM_COMMANDS, 0, 0)

    def set_setting(self, key, value):
        """Change one setting the way the settings window would, and tell the running copy."""
        path = os.path.join(self.data, "Bounds", "settings.ini")
        lines = [l for l in open(path).read().splitlines() if not l.startswith(key + "=")]
        lines.append(f"{key}={value}")
        open(path, "w").write("\n".join(lines) + "\n")
        self.send_cmd("reload-settings")

    def move(self, x, y, drag=False):
        self.cursor = (x, y)
        user32.PostMessageW(self.ctl, WM_DEMO_CURSOR, 0, pack(x, y))
        h = self.panel_at(x, y)
        if self.test and h != self.over:
            if self.over:
                user32.PostMessageW(self.over, WM_MOUSELEAVE, 0, 0)
            self.over = h
        if h:
            l, t, _, _ = window_rect(h)
            user32.PostMessageW(h, WM_MOUSEMOVE, 1 if drag else 0, pack(x - l, y - t))
        return h

    def glide(self, x, y, secs, drag=False, marquee_from=None):
        """Move the pointer smoothly, recording as it goes."""
        x0, y0 = self.cursor
        # A hand moves in a slight curve; a drag goes straight.
        bend = 0 if drag or marquee_from else 0.06
        t0 = time.perf_counter()
        while True:
            f = min(1.0, (time.perf_counter() - t0) / secs)
            e = f * f * f * (f * (6 * f - 15) + 10)
            arc = math.sin(math.pi * e) * bend
            cx, cy = x0 + (x - x0) * e + (y - y0) * arc, y0 + (y - y0) * e - (x - x0) * arc
            if marquee_from:
                self.marquee = (marquee_from, (cx, cy))
            self.move(cx, cy, drag)
            self.shot()
            if f >= 1.0:
                break

    def hold(self, secs):
        t0 = time.perf_counter()
        while time.perf_counter() - t0 < secs:
            self.shot()

    def change(self, cmd, label):
        """Send a command that changes the look, and change the label in the very frame that shows it."""
        before = self.frames[-1][1]
        self.send_cmd(cmd)
        for _ in range(25):
            self.shot()
            if ImageChops.difference(self.frames[-1][1], before).getbbox():
                self.frames.pop()
                break
        self.label = label

    def click(self, x, y, double=False, hold_after=0.15):
        h = self.panel_at(x, y)
        self.rings.append([x, y, time.perf_counter()])
        if h:
            l, t, _, _ = window_rect(h)
            lp = pack(x - l, y - t)
            user32.PostMessageW(h, WM_MOUSEMOVE, 0, lp)
            user32.SendMessageW(h, WM_LBUTTONDOWN, 1, lp)
            user32.SendMessageW(h, WM_LBUTTONUP, 0, lp)
            if double:
                # (Bounds acts on the double-click itself; a further button-up is not needed.)
                user32.SendMessageW(h, WM_LBUTTONDBLCLK, 1, lp)
        self.hold(hold_after)
        return h

    def choose(self, line, hold_after=1.0):
        """Right-click the bound under the pointer and choose this line of its menu."""
        x, y = self.cursor
        h = self.panel_at(x, y)
        l, t, _, _ = window_rect(h)
        user32.PostMessageW(h, WM_RBUTTONUP, 0, pack(x - l, y - t))
        self.hold(0.7)
        menu = windows_of(self.proc.pid, "#32768")[0]
        lines = user32.SendMessageW(menu, 0x01E1, 0, 0)  # MN_GETHMENU
        at, name = None, ctypes.create_unicode_buffer(80)
        for i in range(user32.GetMenuItemCount(lines)):
            user32.GetMenuStringW(lines, i, name, 80, 0x400)
            if name.value == line:
                at = i
        spot = W.RECT()
        user32.GetMenuItemRect(None, lines, at, ctypes.byref(spot))
        to = spot.left + int((spot.right - spot.left) * 0.42), (spot.top + spot.bottom) // 2
        x0, y0 = self.cursor
        t0, over = time.perf_counter(), None
        while (f := (time.perf_counter() - t0) / 0.8) < 1.0:
            e = f * f * f * (f * (6 * f - 15) + 10)
            self.cursor = x0 + (to[0] - x0) * e, y0 + (to[1] - y0) * e
            now = user32.MenuItemFromPoint(None, lines, W.POINT(int(self.cursor[0]), int(self.cursor[1])))
            if now != over and now >= 0:
                user32.PostMessageW(menu, 0x01E5, now, 0)  # MN_SELECTITEM
                over = now
            self.shot()
        user32.PostMessageW(menu, 0x01E5, at, 0)
        self.hold(0.35)
        self.rings.append([*to, time.perf_counter()])
        user32.PostMessageW(menu, WM_KEYDOWN, 0x0D, 0)
        self.hold(hold_after)

    def drag_title(self, h, grab, to, secs=1.0, still=None):
        """Drag a bound by its title bar: press at `grab` (screen), glide to `to`, release."""
        l, t, _, _ = window_rect(h)
        self.glide(*grab, 0.5)
        user32.SendMessageW(h, WM_LBUTTONDOWN, 1, pack(grab[0] - l, grab[1] - t))
        self.pressed = True
        x0, y0 = grab
        t0 = time.perf_counter()
        while True:
            f = min(1.0, (time.perf_counter() - t0) / secs)
            e = f * f * f * (f * (6 * f - 15) + 10)
            cx, cy = x0 + (to[0] - x0) * e, y0 + (to[1] - y0) * e
            self.cursor = (cx, cy)
            user32.SendMessageW(self.ctl, WM_DEMO_CURSOR, 0, pack(cx, cy))
            user32.SendMessageW(h, WM_MOUSEMOVE, 1, pack(cx - l, cy - t))
            self.shot()
            if f >= 1.0:
                break
        if still:
            self.hold(0.3)
            name, crop = still if isinstance(still, tuple) else (still, None)
            self.save_still(name, crop)
        user32.SendMessageW(h, WM_LBUTTONUP, 0, pack(to[0] - l, to[1] - t))
        self.pressed = False

    def type_text(self, text):
        hosts = windows_of(self.proc.pid, "BoundsEditHost", self.desk)
        if not hosts:
            return
        edit = user32.FindWindowExW(hosts[0], None, "Edit", None)
        user32.SendMessageW(edit, 0x00B1, 0, -1)  # select all
        for ch in text:
            user32.SendMessageW(edit, WM_CHAR, ord(ch), 0)
            self.hold(0.09)
        self.hold(0.3)
        user32.SendMessageW(edit, WM_KEYDOWN, 0x0D, 0)

    # -- frames
    def shot(self):
        wait = self.next_shot - time.perf_counter()
        if wait > 0:
            time.sleep(wait)
        self.next_shot = max(self.next_shot + 1 / FPS, time.perf_counter())
        rx, ry = self.region
        frame = grab_screen(rx, ry, REGION_W, REGION_H).convert("RGBA")
        # Translucent marks go on an overlay, then blend in.
        over = Image.new("RGBA", frame.size, (0, 0, 0, 0))
        d = ImageDraw.Draw(over)
        if self.marquee:
            (ax, ay), (bx, by) = self.marquee
            box = [min(ax, bx) - rx, min(ay, by) - ry, max(ax, bx) - rx, max(ay, by) - ry]
            d.rectangle(box, fill=(0, 102, 204, 60), outline=(51, 153, 255, 255))
        now = time.perf_counter()
        for ring in self.rings:
            age = now - ring[2]
            if age < 0.45:
                r = 8 + age * 40
                a = int(255 * (1 - age / 0.45))
                d.ellipse([ring[0] - rx - r, ring[1] - ry - r, ring[0] - rx + r, ring[1] - ry + r], outline=(255, 255, 255, a), width=2)
        frame.alpha_composite(over)
        for text, box, t0 in self.captions:
            age = now - t0
            if age < 0:
                continue
            f = min(1.0, age / 0.6)
            f = f * f * (3 - 2 * f)
            l, t, r, b = [v - o for v, o in zip(box, (rx, ry, rx, ry))]
            size = int(min((b - t) * 0.36, (r - l) * 0.17) * (0.85 + 0.15 * f))
            font = lexend(size, 700)
            cap = Image.new("RGBA", frame.size, (0, 0, 0, 0))
            cd = ImageDraw.Draw(cap)
            # Centred on the bound's middle (where its "Drag icons here" line is), with a soft dark
            # edge that also hides that line.
            cx, cy = (l + r) // 2, (t + b) // 2 + int(size * 0.08)
            glow = Image.new("RGBA", frame.size, (0, 0, 0, 0))
            ImageDraw.Draw(glow).text((cx, cy + 3), text, font=font, anchor="mm", fill=(0, 0, 0, int(170 * f)), stroke_width=max(4, size // 9), stroke_fill=(0, 0, 0, int(170 * f)))
            from PIL import ImageFilter
            frame.alpha_composite(glow.filter(ImageFilter.GaussianBlur(size // 14)))
            cd.text((cx, cy), text, font=font, anchor="mm", fill=(255, 255, 255, int(255 * f)))
            frame.alpha_composite(cap)
        if self.label:
            font = lexend(20)
            bb = ImageDraw.Draw(frame).textbbox((0, 0), self.label, font=font)
            tw, th = bb[2] - bb[0], bb[3] - bb[1]
            pill = Image.new("RGBA", frame.size, (0, 0, 0, 0))
            pd = ImageDraw.Draw(pill)
            pd.rounded_rectangle([18, 16, 18 + tw + 28, 16 + th + 24], radius=14, fill=(14, 16, 20, 200))
            pd.text((18 + 14, 16 + 10 - bb[1]), self.label, font=font, fill=(240, 242, 246, 255))
            frame.alpha_composite(pill)
        pos = (self.cursor[0] - rx, self.cursor[1] - ry) if self.cursor else None
        self.frames.append((time.perf_counter(), frame.convert("RGB"), pos))

    def save_still(self, name, crop=None):
        """The newest frame as a picture for the README (with the pointer drawn in)."""
        self.shot()
        _, frame, pos = self.frames[-1]
        img = frame.convert("RGBA")
        if pos:
            img.alpha_composite(pointer(self.dpi / 96), (int(pos[0]) - 1, int(pos[1]) - 1))
        if crop:
            img = img.crop(crop)
        os.makedirs(STILLS, exist_ok=True)
        path = os.path.join(STILLS, f"{name}.png")
        img.convert("RGB").save(path, optimize=True)
        print(f"still {name}: {img.width}x{img.height} -> {path}")
        return img

    def save(self, fade=0.45, loop=True):
        """Write a GIF: real frame times; a looping one cross-fades back to its first frame, a
        one-shot one stops on its last."""
        if not self.frames:
            return
        os.makedirs(OUT, exist_ok=True)
        times = [t for t, _, _ in self.frames]
        imgs = [(f, c) for _, f, c in self.frames]
        # Resample to a steady frame rate.
        out, t, step = [], times[0], 1.0 / FPS
        i = 0
        while t <= times[-1]:
            while i + 1 < len(times) and times[i + 1] <= t:
                i += 1
            out.append(imgs[i])
            t += step
        n = max(1, int(fade * FPS)) if loop else 0
        (last, lc), (first, fc) = out[-1], out[0]
        for k in range(n):
            f = (k + 1) / (n + 1)
            c = (lc[0] + (fc[0] - lc[0]) * f, lc[1] + (fc[1] - lc[1]) * f) if lc and fc else (fc or lc)
            out.append((Image.blend(last, first, f), c))
        noise = bayer_noise(out[0][0].width, out[0][0].height)
        # One palette for the whole recording (so unchanged parts of a frame cost nothing), taken from every
        # distinct frame, small, so colours that only appear briefly still get a place. Greys are added for the
        # pointer, and one entry stays free: it marks what did not change since the frame before.
        small, seen = [], set()
        for o, _ in out:
            sm = o.resize((o.width // 3, o.height // 3), Image.BOX)
            key = sm.resize((24, 14)).tobytes()
            if key not in seen:
                seen.add(key)
                small.append(sm)
        small = small[:: max(1, len(small) // 60)]
        strip = Image.new("RGB", (small[0].width, small[0].height * len(small)))
        for k, o in enumerate(small):
            strip.paste(o, (0, k * o.height))
        greys = [v for g in (0, 36, 73, 109, 146, 182, 219, 255) for v in (g, g, g)]
        base = strip.quantize(colors=247, method=Image.Quantize.MEDIANCUT, kmeans=3, dither=Image.Dither.NONE)
        p = (base.getpalette() or [])[: 247 * 3]
        p += [0] * (247 * 3 - len(p)) + greys
        palimg = Image.new("P", (1, 1))
        palimg.putpalette(p + [0, 0, 0])
        arrow = pointer(self.dpi / 96)
        pal, last_key, times_ms = [], None, []
        for img, c in out:
            at = (int(c[0]) - 1, int(c[1]) - 1) if c else None
            key = (id(img), at)
            if key == last_key:  # nothing new: show the frame before for longer
                times_ms[-1] += 1000 // FPS
                continue
            last_key = key
            img = ImageChops.add(img, noise, 1.0, -128)
            if at:
                img.paste(arrow, at, arrow)
            pal.append(img.quantize(palette=palimg, dither=Image.Dither.NONE).point([247 if v == 255 else v for v in range(256)]))
            times_ms.append(1000 // FPS)
        path = os.path.join(OUT, f"{self.name}.gif")
        extra = {"loop": 0} if loop else {}
        # (Pillow writes only what changed; entry 255 marks the rest as see-through.)
        pal[0].save(path, save_all=True, append_images=pal[1:], duration=times_ms, optimize=True, transparency=255, disposal=1, **extra)
        print(f"{self.name}: {len(pal)} frames, {sum(times_ms) / 1000:.1f} s, {os.path.getsize(path) // 1024} KB")


def make_files(root):
    """A small, tidy set of files for the portals to show."""
    tree = {
        "Documents": ["Budget 2026.xlsx", "Trip plan.docx", "Notes.txt"],
        "Documents/Photos": ["Beach.jpg", "Mountains.jpg", "Birthday.jpg", "Garden.png"],
        "Documents/Music": ["Playlist.m3u", "Live set.mp3"],
        "Documents/Work": ["Report.pdf", "Slides.pptx"],
        "Downloads": ["Mountains.jpg", "Forest.jpg", "Trip plan.pdf", "City.jpg", "Notes.txt", "Beach.jpg", "Morning.mp3", "Sunset.jpg"],
        "Games": ["Racing.url", "Puzzle.url", "Space.url", "Chess.url", "Cards.url"],
        "Music": ["Album one.mp3", "Album two.mp3", "Podcast.mp3"],
        "Videos": ["Holiday.mp4", "Concert.mp4"],
        "Work": ["Invoice.pdf", "Ideas.txt", "Plan.docx", "Data.csv"],
        "Work/Invoices": ["Invoice January.pdf", "Invoice February.pdf", "Invoice March.pdf"],
        "Inbox": ["Invoice April.pdf", "Invoice May.pdf", "Trip tickets.pdf", "Trip packing list.txt"],
    }
    for folder, names in tree.items():
        p = os.path.join(root, *folder.split("/"))
        os.makedirs(p, exist_ok=True)
        for n in names:
            fp = os.path.join(p, n)
            if n.endswith(".url"):
                open(fp, "w").write("[InternetShortcut]\nURL=https://example.com/\n")
            elif n.endswith((".jpg", ".png")):
                Image.new("RGB", (64, 64), (80, 140, 220)).save(fp)
            else:
                open(fp, "w").write("demo\n")


def cells(cols, rows):
    """The size (in scene units) of a bound that shows so many whole columns and rows of icons."""
    sp = user32.SendMessageW(listview(), 0x1033, 0, 0)  # LVM_GETITEMSPACING
    cw, ch = (sp & 0xFFFF) or 75, (sp >> 16) or 91
    return math.ceil((cols * cw + 24) / K), math.ceil((40 + rows * ch) / K)


def bound(i, title, x, y, w, h, folder, theme="dark", **extra):
    keys = "".join(f"{k}={v}\n" for k, v in extra.items())
    return f"[bound {i}]\ntitle={title}\nx={x}\ny={y}\nw={w}\nh={h}\ntheme={theme}\nportal={{files}}\\{folder}\n{keys}"


# ---------------------------------------------------------------- the real desktop

class Real(Demo):
    """A scene with the real mouse and real files on the desktop. `icons` are (file under --files, x, y in the
    scene) to lay out; `inside` are files that start in a bound (their paths go into the bounds as {desktop})."""
    real = True

    def __init__(self, exe, name, bounds_ini, icons=(), inside=(), **more):
        super().__init__(exe, name, bounds_ini, **more)
        b = ctypes.create_unicode_buffer(260)
        ctypes.WinDLL("shell32").SHGetFolderPathW(None, 0x10, None, 0, b)  # CSIDL_DESKTOPDIRECTORY
        self.desktop = b.value
        self.icons, self.inside, self.placed = icons, inside, []
        self.bounds_ini = bounds_ini.replace("{desktop}", self.desktop)

    def put(self, name):
        """Copy a file or folder from the demo files to the desktop."""
        src, dst = os.path.join(self.files, name), os.path.join(self.desktop, os.path.basename(name))
        if os.path.exists(dst):
            raise SystemExit(f"{dst} is there already; this scene would overwrite it")
        self.placed.append(dst)
        if os.path.isdir(src):
            os.makedirs(dst)
            ini = os.path.join(src, "desktop.ini")
            if os.path.exists(ini):  # its own icon
                shutil.copy(ini, dst)
                ctypes.windll.kernel32.SetFileAttributesW(os.path.join(dst, "desktop.ini"), 6)
                ctypes.windll.kernel32.SetFileAttributesW(dst, 1)
        else:
            shutil.copyfile(src, dst)
        ctypes.WinDLL("shell32").SHChangeNotify(0x2 if os.path.isfile(dst) else 0x8, 0x1005, ctypes.c_wchar_p(dst), None)
        return dst

    def prepare(self):
        for name, _, _ in self.icons:
            self.put(name)
        for name in self.inside:
            self.put(name)
        if self.placed:
            time.sleep(1.5)
        for name, x, y in self.icons:
            place_icon(os.path.splitext(os.path.basename(name))[0], *self.p(x, y))
        time.sleep(0.3)

    def stop(self):
        if self.proc:  # let it close properly: it puts the icons back
            subprocess.run([self.exe, "--quit"], env=self.env)
            try:
                self.proc.wait(8)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()
            self.proc = None
        for f in self.placed:
            ctypes.windll.kernel32.SetFileAttributesW(f, 0x80 if os.path.isfile(f) else 0x10)
            if os.path.isdir(f):
                shutil.rmtree(f, ignore_errors=True)
            elif os.path.exists(f):
                os.remove(f)
            ctypes.WinDLL("shell32").SHChangeNotify(0x4 if not os.path.isdir(f) else 0x10, 0x1005, ctypes.c_wchar_p(f), None)
        self.placed = []
        super().stop()

    def move(self, x, y, drag=False):
        self.cursor = (x, y)
        sw, sh = user32.GetSystemMetrics(0), user32.GetSystemMetrics(1)
        user32.mouse_event(0x8001, int((x + 0.5) * 65536 / sw), int((y + 0.5) * 65536 / sh), 0, None)

    def button(self, down):
        user32.mouse_event(0x0002 if down else 0x0004, 0, 0, 0, None)

    def click(self, x, y, double=False, hold_after=0.15):
        self.rings.append([x, y, time.perf_counter()])
        for k in range(2 if double else 1):
            self.button(True)
            time.sleep(0.03)
            self.button(False)
            time.sleep(0.05 if double and not k else 0)
        self.hold(hold_after)

    def keys(self, *codes):
        """Press keys together (virtual key codes)."""
        for c in codes:
            user32.keybd_event(c, 0, 0, 0)
        time.sleep(0.03)
        for c in reversed(codes):
            user32.keybd_event(c, 0, 2, 0)

    def write(self, text, pause=0.13):
        for ch in text:
            self.keys(user32.VkKeyScanW(ord(ch)) & 0xFF)
            self.hold(pause)

    def drag(self, a, b, secs):
        self.glide(*a, 0.7)
        self.hold(0.15)
        self.button(True)
        self.hold(0.12)
        self.glide(*b, secs, drag=True)
        self.hold(0.15)
        self.button(False)


class LVITEM(ctypes.Structure):
    _fields_ = [("mask", W.UINT), ("iItem", ctypes.c_int), ("iSubItem", ctypes.c_int), ("state", W.UINT), ("stateMask", W.UINT),
                ("pszText", ctypes.c_void_p), ("cchTextMax", ctypes.c_int), ("iImage", ctypes.c_int), ("lParam", ctypes.c_ssize_t), ("rest", ctypes.c_byte * 40)]


def listview():
    desk = user32.FindWindowW("Progman", None)
    dv = user32.FindWindowExW(desk, None, "SHELLDLL_DefView", None)
    worker = None
    while not dv:
        worker = user32.FindWindowExW(None, worker, "WorkerW", None)
        if not worker:
            return None
        dv = user32.FindWindowExW(worker, None, "SHELLDLL_DefView", None)
    return user32.FindWindowExW(dv, None, "SysListView32", None)


def desktop_names():
    """The names on the desktop, in the order Explorer keeps them."""
    k = ctypes.WinDLL("kernel32")
    k.OpenProcess.restype, k.VirtualAllocEx.restype = W.HANDLE, ctypes.c_void_p
    k.VirtualAllocEx.argtypes = [W.HANDLE, ctypes.c_void_p, ctypes.c_size_t, W.DWORD, W.DWORD]
    k.VirtualFreeEx.argtypes = [W.HANDLE, ctypes.c_void_p, ctypes.c_size_t, W.DWORD]
    k.WriteProcessMemory.argtypes = k.ReadProcessMemory.argtypes = [W.HANDLE, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p]
    k.CloseHandle.argtypes = [W.HANDLE]
    lv = listview()
    h = k.OpenProcess(0x38, False, pid_of(lv))
    mem = k.VirtualAllocEx(h, None, 4096, 0x3000, 4)
    names = []
    for i in range(user32.SendMessageW(lv, 0x1004, 0, 0)):  # LVM_GETITEMCOUNT
        it = LVITEM(mask=1, iItem=i, pszText=mem + 512, cchTextMax=260)
        k.WriteProcessMemory(h, mem, ctypes.byref(it), ctypes.sizeof(it), None)
        user32.SendMessageW(lv, 0x1000 + 115, i, mem)  # LVM_GETITEMTEXTW
        b = ctypes.create_unicode_buffer(260)
        k.ReadProcessMemory(h, mem + 512, b, 520, None)
        names.append(b.value)
    k.VirtualFreeEx(h, mem, 0, 0x8000)
    k.CloseHandle(h)
    return names


def place_icon(name, x, y):
    """Put a desktop icon's cell at a point (Explorer lines it up with its grid)."""
    names = [os.path.splitext(n)[0] if os.path.splitext(n)[1].lower() in (".txt", ".jpg", ".pdf", ".mp3", ".mp4", ".lnk") else n for n in desktop_names()]
    if name in names:
        user32.SendMessageW(listview(), 0x100F, names.index(name), pack(x, y))  # LVM_SETITEMPOSITION
    else:
        print(f"  not on the desktop: {name}")


def icon_centre(name):
    """The middle of a desktop icon's picture, on the screen."""
    k = ctypes.WinDLL("kernel32")
    names = [os.path.splitext(n)[0] if "." in n else n for n in desktop_names()]
    lv = listview()
    k.OpenProcess.restype, k.VirtualAllocEx.restype = W.HANDLE, ctypes.c_void_p
    h = k.OpenProcess(0x38, False, pid_of(lv))
    mem = k.VirtualAllocEx(h, None, 4096, 0x3000, 4)
    r = RECT(1, 0, 0, 0)  # LVIR_ICON
    k.WriteProcessMemory(h, mem, ctypes.byref(r), 16, None)
    user32.SendMessageW(lv, 0x100E, names.index(name), mem)  # LVM_GETITEMRECT
    k.ReadProcessMemory(h, mem, ctypes.byref(r), 16, None)
    k.VirtualFreeEx(h, mem, 0, 0x8000)
    k.CloseHandle(h)
    return (r.left + r.right) // 2, (r.top + r.bottom) // 2


def items(*names):
    return "".join(f"item={{desktop}}\\{n}\n" for n in names)


# ---------------------------------------------------------------- scenes

def pop_row(d, h, k):
    """The middle of row k in the little Create menu, or in the list beside it."""
    l, t, _, _ = window_rect(h)
    return (l + 70, t + int(1 + d.s(4) + d.s(30) * (k + 0.5)))


def draw_a_bound(d, a, b, still=None):
    """Drag across the desktop and choose Create Bound Here; returns the new bound's window."""
    d.hold(0.5)
    d.glide(*a, 0.7)
    d.hold(0.1)
    d.glide(*b, 1.2, marquee_from=a)
    d.marquee = None
    user32.SendMessageW(d.ctl, WM_BAND_START, 0, pack(*a))
    user32.SendMessageW(d.ctl, WM_BAND_END, 1, pack(*b))
    d.hold(0.5)
    pops = windows_of(d.proc.pid, "BoundsPop")
    if not pops:
        return None
    if still:
        d.save_still(*still)
    l, t, _, _ = window_rect(pops[0])
    row = pop_row(d, pops[0], 0)
    d.glide(*row, 0.6)
    user32.SendMessageW(pops[0], WM_MOUSEMOVE, 0, pack(row[0] - l, row[1] - t))
    d.hold(0.35)
    d.rings.append([row[0], row[1], time.perf_counter()])
    user32.SendMessageW(pops[0], WM_LBUTTONUP, 0, pack(row[0] - l, row[1] - t))
    d.hold(0.7)
    p = d.panels()
    return p[0] if p else None


def name_it(d, h, text):
    l, t, r, _ = window_rect(h)
    title = ((l + r) // 2, t + int(d.s(14)))
    d.glide(*title, 0.6)
    d.click(*title, hold_after=0.45)
    d.type_text(text)


def scene_create(exe):
    d = Demo(exe, "create", "")
    d.start()
    h = draw_a_bound(d, d.p(150, 100), d.p(640, 390), ("create-menu", (60, 40, 800, 450)))
    if h:
        name_it(d, h, "Games")
    d.hold(1.2)
    d.glide(*d.p(880, 480), 0.7)
    d.hold(0.6)
    return d


def scene_welcome(exe):
    """Draw a bound; "Welcome!" appears in it, and the picture stays there."""
    d = Demo(exe, "welcome", "")
    d.once = True
    d.no_hint = True
    d.start()
    h = draw_a_bound(d, d.p(110, 80), d.p(640, 390))
    if h:
        name_it(d, h, "Bounds")
        d.hold(0.3)
        d.glide(*d.p(880, 500), 0.7)
        d.captions.append(("Welcome!", window_rect(h), time.perf_counter()))
    d.hold(2.0)
    return d


def scene_widgets(exe):
    """Draw an area, choose Notes from the list of widgets, and write in it, beside a calendar and a clock with a script."""
    ini = ("[bound 1]\ntitle=Clock with hands\nx=690\ny=50\nw=210\nh=210\ntheme=dark\nbar=3\nwidget=custom 1 hands\n"
           "[bound 2]\ntitle=Calendar\nx=690\ny=285\nw=210\nh=210\ntheme=dark\nbar=3\nwidget=calendar\n")
    d = Real(exe, "widgets", ini)
    os.makedirs(os.path.join(d.data, "Bounds", "widgets"))
    shutil.copy(os.path.join(ROOT, "site", "wiki", "files", "widgets", "hands.lua"), os.path.join(d.data, "Bounds", "widgets"))
    d.start()
    before = d.panels()
    d.hold(0.5)
    a, b = d.p(50, 60), d.p(400, 330)
    d.glide(*a, 0.7)
    d.button(True)
    d.hold(0.1)
    d.glide(*b, 1.2, drag=True)
    d.hold(0.1)
    d.button(False)
    d.hold(0.5)
    menu = windows_of(d.proc.pid, "BoundsPop")
    if not menu:
        raise SystemExit("the menu did not open")
    d.glide(*pop_row(d, menu[0], 2), 0.6)
    d.hold(0.8)
    lists = [h for h in windows_of(d.proc.pid, "BoundsPop") if h != menu[0]]
    if not lists:
        raise SystemExit("the list of widgets did not open")
    # Across to the list, then down to Notes.
    d.glide(*pop_row(d, lists[0], 0), 0.6)
    d.glide(*pop_row(d, lists[0], 2), 0.4)
    d.hold(0.35)
    d.click(*d.cursor, hold_after=0.6)
    new = [h for h in d.panels() if h not in before]
    if not new:
        raise SystemExit("there is no new widget")
    l, t, _, _ = window_rect(new[0])
    d.glide(l + 60, t + int(d.s(70)), 0.6)
    d.click(*d.cursor, hold_after=0.4)
    write(d, "This weekend\r* water the plants\rbread, milk, eggs\rcall home")
    d.glide(*d.p(560, 470), 0.7)
    d.hold(1.6)
    return d


def write(d, text):
    """Type into the note that is open."""
    hosts = windows_of(d.proc.pid, "BoundsEditHost", d.desk)
    if not hosts:
        raise SystemExit("the note did not open")
    edit = user32.FindWindowExW(hosts[0], None, "Edit", None)
    for ch in text:
        user32.SendMessageW(edit, WM_CHAR, ord(ch), 0)
        d.hold(0.18 if ch == "\r" else 0.055)
    d.hold(0.3)
    user32.SendMessageW(edit, WM_KEYDOWN, 0x1B, 0)


def scene_playing(exe):
    """The widget Now Playing of the store, in two sizes: the next song, then its bar and its buttons turned off in the
    menu. (Have a few songs playing before this scene, with covers, the first one near its end.)"""
    d = Demo(exe, "playing", "[bound 1]\ntitle=Now Playing\nx=50\ny=90\nw=530\nh=260\ntheme=dark\nwidget=custom 1 now-playing\n"
             "[bound 2]\ntitle=Now Playing\nx=620\ny=60\nw=226\nh=340\ntheme=midnight\nbar=3\nwidget=custom 2 now-playing\n")
    widgets = os.path.join(d.data, "Bounds", "widgets")
    os.makedirs(widgets)
    shutil.copy(os.path.join(ROOT, "site", "wiki", "files", "widgets", "now-playing.lua"), widgets)
    with open(os.path.join(d.data, "Bounds", "widget-permissions.txt"), "w") as f:
        f.write("allow\tnow-playing\tplaying\n")
    d.start()
    l, t, r, b = window_rect(d.panel_at(*d.p(300, 200)))
    on = l + int((r - l) * 0.7), t + int((b - t) * 0.75)
    d.hold(1.6)
    d.glide(*on, 0.8)
    d.click(*on, hold_after=2.4)
    d.glide(*d.p(660, 88), 0.9)
    d.choose("Progress bar", 1.5)
    d.glide(*d.p(660, 88), 0.6)
    d.choose("Buttons", 1.2)
    d.glide(*d.p(600, 470), 0.7)
    d.hold(1.4)
    return d


def scene_photos(exe):
    """The widget Photos of the store: a click shows the next picture, and it fills any size."""
    d = Demo(exe, "photos", "[bound 1]\ntitle=Photos\nx=90\ny=80\nw=430\nh=320\ntheme=dark\nwidget=custom 1 photos\n"
             "[bound 2]\ntitle=Photos\nx=650\ny=150\nw=230\nh=230\ntheme=dark\nbar=3\nwidget=custom 2 photos\n")
    widgets = os.path.join(d.data, "Bounds", "widgets")
    os.makedirs(os.path.join(widgets, "photos"))
    package = os.path.join(ROOT, "site", "packages", "photos")
    shutil.copy(os.path.join(package, "widget.lua"), os.path.join(widgets, "photos.lua"))
    shutil.copy(os.path.join(package, "hills.jpg"), os.path.join(widgets, "photos"))
    for f in sorted(os.listdir(os.path.join(d.files, "Photos"))):
        if f.lower().endswith((".jpg", ".png")):
            shutil.copy(os.path.join(d.files, "Photos", f), os.path.join(widgets, "photos"))
    d.start()
    h = d.panel_at(*d.p(300, 250))
    l, t, r, b = window_rect(h)
    d.hold(0.8)
    d.glide((l + r) // 2, (t + b) // 2, 0.8)
    for _ in range(3):
        d.click(*d.cursor, hold_after=1.1)
    d.glide(r - 3, b - 3, 0.6)
    d.drag_title(h, (r - 3, b - 3), (r + int(d.s(70)), b - int(d.s(60))), 1.2)
    d.hold(0.7)
    l, t, r, b = window_rect(h)
    d.drag_title(h, (r - 3, b - 3), (r - int(d.s(190)), b + int(d.s(100))), 1.4)
    d.hold(0.7)
    d.glide(*d.p(600, 490), 0.6)
    d.hold(0.6)
    return d


def scene_fill(exe):
    """Drag icons from the desktop into a bound."""
    w, h = cells(5, 2)
    ini = f"[bound 1]\ntitle=Home\nx=370\ny=120\nw={w}\nh={h}\ntheme=dark\n" + items("House", "Garden")
    d = Real(exe, "fill", ini, icons=[("Home\\Recipes", 90, 100), ("Home\\Travel", 90, 210), ("Home\\Shopping list.txt", 90, 320)], inside=["Home\\House", "Home\\Garden"])
    d.start()
    l, t, r, b = window_rect(d.panels()[0])
    d.hold(0.5)
    for k, name in enumerate(("Recipes", "Travel", "Shopping list")):
        d.drag(icon_centre(name), (l + 45 + 75 * (k + 2), t + 62), 1.0)
        d.hold(0.7)
    d.glide(r + 60, b + 30, 0.7)
    d.hold(0.9)
    return d


def scene_gather(exe):
    """Select icons on the desktop and make a bound of them."""
    names = ("Home\\House", "Home\\Letters", "Home\\Garden", "Home\\Shopping list.txt", "Home\\Recipes", "Home\\Receipts")
    spots = ((210, 130), (480, 239), (390, 130), (300, 239), (210, 348), (390, 348))
    d = Real(exe, "gather", "", icons=[(n, *xy) for n, xy in zip(names, spots)])
    d.start()
    a, b = d.p(180, 85), d.p(590, 440)
    d.hold(0.6)
    d.glide(*a, 0.7)
    d.button(True)
    d.hold(0.1)
    d.glide(*b, 1.3, drag=True)
    d.hold(0.1)
    d.button(False)
    d.hold(0.7)
    pops = windows_of(d.proc.pid, "BoundsPop")
    if pops:
        l, t, r, bt = window_rect(pops[0])
        row = (l + 80, (t + bt) // 2)
        d.glide(*row, 0.6)
        d.hold(0.35)
        d.click(*row, hold_after=1.0)
    p = d.panels()
    if p:
        name_it(d, p[0], "Home")
    d.glide(*d.p(860, 470), 0.7)
    d.hold(1.2)
    return d


def scene_sort(exe):
    """New files on the desktop go into the bound chosen for their type."""
    w, h = cells(3, 1)
    ini = "".join(f"[bound {i}]\ntitle={title}\nx={x}\ny={y}\nw={w}\nh={h}\ntheme={theme}\n" + items(first) for i, title, x, y, theme, first in (
        (1, "Pictures", 325, 80, "sunset", "Forest.jpg"), (2, "Documents", 640, 80, "midnight", "Ideas.txt"),
        (3, "Music", 325, 275, "forest", "Morning.mp3"), (4, "Folders", 640, 275, "paper", "Letters")))
    d = Real(exe, "sort", ini, inside=["Photos\\Forest.jpg", "Work\\Ideas.txt", "Music\\Morning.mp3", "Home\\Letters"],
             settings="sort_rules=pictures:1,documents:2,media:3,folders:4\n", at="corner")
    d.start()
    d.move(*d.p(250, 480))
    d.hold(1.0)
    for n in ("Photos\\Beach.jpg", "Documents\\Trip plan.pdf", "Music\\Road trip.mp3", "Home\\Recipes"):
        d.put(n)
        d.hold(2.1)
    d.hold(1.2)
    return d


def scene_names(exe):
    """New files on the desktop go into the bound chosen for a word in their name."""
    w, h = cells(3, 1)
    ini = "".join(f"[bound {i}]\ntitle={title}\nx={x}\ny=150\nw={w}\nh={h}\ntheme={theme}\n" for i, title, x, theme in ((1, "Invoices", 325, "midnight"), (2, "Trip", 640, "sunset")))
    d = Real(exe, "names", ini, settings='sort_rules="invoice:1,"trip:2\n', at="corner")
    d.start()
    d.move(*d.p(250, 480))
    d.hold(0.9)
    for n in ("Inbox\\Invoice April.pdf", "Inbox\\Trip tickets.pdf", "Photos\\Beach.jpg", "Inbox\\Invoice May.pdf", "Inbox\\Trip packing list.txt"):
        d.put(n)
        d.hold(1.9)
    d.hold(1.2)
    return d


def scene_search(exe):
    """Ctrl+F in a folder link: what has the word in its name, from the folders inside as well."""
    d = Real(exe, "search", bound(1, "Work", 230, 140, *cells(5, 2), "Work", theme="glass"))
    d.start()
    l, t, r, b = window_rect(d.panels()[0])
    spot = (r - 50, b - 45)  # (nothing there: two rows of five, and eight items)
    d.hold(0.7)
    d.glide(*spot, 0.7)
    d.click(*spot, hold_after=0.3)
    d.label = "Ctrl + F"
    d.keys(0x11, ord("F"))
    d.hold(0.8)
    d.write("invoice")
    d.label = None
    d.hold(2.2)
    d.label = "Esc"
    d.keys(0x1B)
    d.hold(1.0)
    d.label = None
    d.hold(0.5)
    return d


def scene_several(exe):
    """A box round two bounds, and both move when one is dragged. The third stays."""
    size = cells(3, 1)
    d = Real(exe, "several", bound(1, "School", 70, 90, *size, "School", theme="forest") + bound(2, "Home", 70, 290, *size, "Home", theme="forest")
             + bound(3, "Music", 610, 290, *size, "Music", theme="midnight"))
    d.start()
    h = d.panel_at(*d.p(200, 150))
    l, t, r, b = window_rect(h)
    d.hold(0.6)
    d.drag(d.p(35, 50), d.p(410, 480), 1.3)
    d.hold(0.8)
    grab_pt = (r - 60, t + int(d.s(14)))
    d.drag(grab_pt, (grab_pt[0] + int(222 * K), grab_pt[1] + 3), 1.3)
    d.hold(0.9)
    d.drag((grab_pt[0] + int(222 * K), grab_pt[1] + 3), grab_pt, 1.2)
    d.hold(0.3)
    away = d.p(740, 160)
    d.glide(*away, 0.6)
    d.click(*away, hold_after=0.9)
    return d


def scene_opening(exe):
    """The three ways a rolled-up bound can open."""
    d = Demo(exe, "opening", bound(1, "Apps", 180, 130, *cells(6, 2), "Apps", theme="midnight", rolled=1))
    d.start()
    h = d.panels()[0]
    l, t, r, _ = window_rect(h)
    title = ((l + r) // 2 + 70, t + int(d.s(14)))
    out = (r + 60, t + 190)
    d.glide(*out, 0.3)
    for n, label in ((0, "Opens when pointed at"), (1, "Opens after a pause"), (2, "Opens on a click")):
        d.set_setting("open_on", n)
        d.label = label
        d.hold(0.7)
        d.glide(*title, 0.7)
        if n == 2:
            d.hold(0.7)
            d.click(*title)
        d.hold(1.5 if n == 1 else 0.9)
        d.glide(*out, 0.6)
        d.hold(0.7)
    return d


def scene_rollup(exe):
    d = Demo(exe, "rollup", bound(1, "Apps", 180, 110, *cells(6, 2), "Apps", theme="midnight"))
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    title = (l + 90, t + int(d.s(14)))
    d.hold(0.5)
    d.glide(*title, 0.7)
    d.click(*title, double=True, hold_after=0.6)  # roll up
    d.glide(r + 110, b + 40, 0.6)
    d.hold(0.6)
    d.glide(l + 150, t + int(d.s(14)), 0.7)  # hover: it opens
    d.hold(0.6)
    d.glide(l + 190, t + 110, 0.5)
    d.hold(0.9)
    d.glide(r + 110, t - 20, 0.6)  # leave: it closes
    d.hold(0.8)
    d.glide(*title, 0.6)
    d.click(*title, double=True, hold_after=0.9)  # roll it back down
    d.glide(r + 110, b + 40, 0.6)
    return d


def scene_portal(exe):
    d = Demo(exe, "portal", bound(1, "Documents", 230, 140, *cells(5, 2), "Documents", theme="paper-files", explore=1))
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    sp = user32.SendMessageW(listview(), 0x1033, 0, 0)  # LVM_GETITEMSPACING
    cw = (sp & 0xFFFF) or 75
    # Folders come first: Recipes, School, Travel.
    item = lambda i: (l + int(d.s(6)) + cw * i + cw // 2, t + int(d.s(28 + 6 + 24)))
    d.hold(0.5)
    d.glide(*item(1), 0.8)
    d.click(*item(1), double=True, hold_after=1.7)
    up = (l + int(d.s(39)), t + int(d.s(14)))
    d.glide(*up, 0.7)
    d.click(*up, hold_after=0.9)
    d.glide(*item(2), 0.7)
    d.click(*item(2), double=True, hold_after=1.5)
    d.glide(*up, 0.7)
    d.click(*up, hold_after=0.8)
    d.glide(r + 90, b + 40, 0.7)
    return d


def scene_order(exe):
    """A folder of pictures and papers with previews, sorted one way after the other."""
    d = Demo(exe, "order", bound(1, "Downloads", 240, 140, *cells(5, 2), "Downloads", theme="glass"))
    d.start()
    d.hold(0.4)  # (The previews come a moment after the icons.)
    d.label = "Sort by: Name"
    d.hold(1.6)
    for order, label in (("newest", "Newest first"), ("type", "Type"), ("largest", "Largest first")):
        d.change(f"bound\t1\tset\torder\t{order}", "Sort by: " + label)
        d.hold(1.6)
    return d


def tab_spot(d, h, i, n):
    """The middle of tab i of n (the tabs sit together in the middle of the title bar)."""
    l, t, r, _ = window_rect(h)
    w = min((r - l - 2 * d.s(36)) / n, d.s(170))
    return int((l + r) / 2 + w * (i - (n - 1) / 2)), t + int(d.s(16))


def scene_tabs(exe):
    ini = (bound(1, "Work", 80, 130, *cells(5, 2), "Work", theme="sunset") + bound(2, "Home", 610, 90, *cells(3, 1), "Home", theme="sunset")
           + bound(3, "School", 610, 290, *cells(3, 1), "School", theme="sunset"))
    d = Demo(exe, "tabs", ini)
    d.start()
    a, v, m = d.panel_at(*d.p(200, 200)), d.panel_at(*d.p(700, 150)), d.panel_at(*d.p(700, 350))
    al, at, ar, ab = window_rect(a)
    d.hold(0.5)
    for h in (v, m):
        l, t, r, b = window_rect(h)
        d.drag_title(h, (r - 50, t + int(d.s(14))), (al + 170, at + int(d.s(14))), 1.1)
        d.hold(0.7)
    a = d.panel_at(*d.p(200, 250)) or a
    for i in (1, 0):
        spot = tab_spot(d, a, i, 3)
        d.glide(*spot, 0.6)
        d.click(*spot, hold_after=0.9)
    d.glide(ar + 90, ab + 30, 0.6)
    d.hold(0.4)
    return d


def scene_snap(exe):
    d = Demo(exe, "snap", bound(1, "School", 110, 90, *cells(3, 2), "School", theme="forest") + bound(2, "Home", 560, 210, *cells(3, 2), "Home", theme="forest"))
    d.start()
    a, g = d.panel_at(*d.p(200, 200)), d.panel_at(*d.p(650, 300))
    al, at, ar, ab = window_rect(a)
    gl, gt, gr, gb = window_rect(g)
    d.hold(0.5)
    grab_pt = (gr - 50, gt + int(d.s(14)))
    # Near the first bound: it lines up with its top and keeps the usual gap.
    d.drag_title(g, grab_pt, (grab_pt[0] - (gl - ar) + 22, grab_pt[1] - (gt - at) + 9), 1.3)
    d.hold(1.1)
    gl2, gt2, _, _ = window_rect(g)
    d.drag_title(g, (gl2 + (grab_pt[0] - gl), gt2 + int(d.s(14))), grab_pt, 1.1)
    d.hold(0.6)
    return d


def scene_hide(exe):
    """Double-click the desktop: everything goes, and comes back."""
    ini = ("[bound 1]\ntitle=Home\nx=110\ny=100\nw=330\nh=160\ntheme=cat-nap\n" + items("House", "Garden", "Recipes")
           + "[bound 2]\ntitle=Work\nx=490\ny=100\nw=350\nh=160\ntheme=bookshelf\n" + items("Reports", "Meetings", "Ideas.txt"))
    d = Real(exe, "hide", ini, icons=[("Photos\\Beach.jpg", 130, 370), ("Apps\\Paint.lnk", 240, 370), ("Photos\\City.jpg", 350, 370)],
             inside=["Home\\House", "Home\\Garden", "Home\\Recipes", "Work\\Reports", "Work\\Meetings", "Work\\Ideas.txt"])
    d.start()
    spot = d.p(700, 440)
    d.hold(0.6)
    d.glide(*spot, 0.7)
    d.hold(0.2)
    d.click(*spot, double=True, hold_after=1.9)
    d.click(*spot, double=True, hold_after=1.6)
    return d


def looks(exe, name, order, title, folder, box, secs, **more):
    """One bound going through several looks, each with its name in the corner."""
    d = Demo(exe, name, bound(1, title, *box, folder, theme=order[0][0], **more))
    d.start()
    d.label = order[0][1]
    d.hold(secs)
    for th, label in order[1:]:
        d.change(f"bound\t1\tset\ttheme\t{th}", label)
        d.hold(secs)
    return d


def scene_themes(exe):
    return looks(exe, "themes", (("dark", "Dark"), ("glass", "Glass"), ("light", "Light"), ("sunset", "Sunset"), ("midnight", "Midnight"), ("paper", "Paper")),
                 "School", "School", (240, 140, *cells(5, 2)), 1.2)


def scene_decor(exe):
    return looks(exe, "decor", (("castle", "Castle"), ("cat-nap", "Cat Nap"), ("flower-bush", "Flower Bush"), ("night-city", "Night City"), ("candy-cane", "Candy Cane"),
                                ("campfire", "Campfire"), ("coral-reef", "Coral Reef"), ("bookshelf", "Bookshelf"), ("cherry-blossom", "Cherry Blossom")),
                 "Home", "Home", (240, 180, *cells(5, 2)), 1.4)


def scene_fit(exe):
    """A picture border keeps its corners and fits any size."""
    d = Demo(exe, "fit", bound(1, "School", 110, 130, *cells(3, 1), "School", theme="castle"))
    d.start()
    h = d.panels()[0]
    d.hold(0.7)
    for dx, dy, secs in ((450, 0, 1.5), (-270, 109, 1.3), (180, 0, 1.0)):
        l, t, r, b = window_rect(h)
        d.drag_title(h, (r - 3, b - 3), (r + int(dx * K), b + int(dy * K)), secs)
        d.hold(0.8)
    d.glide(*d.p(880, 490), 0.6)
    d.hold(0.4)
    return d


def scene_layouts(exe):
    """Save an arrangement, move things about, and get it back."""
    ini = (bound(1, "Work", 70, 80, *cells(4, 2), "Work", theme="midnight") + bound(2, "School", 480, 80, *cells(4, 2), "School", theme="midnight")
           + bound(3, "Home", 70, 350, *cells(4, 1), "Home", theme="midnight"))
    d = Demo(exe, "layouts", ini)
    d.start()
    w, p, m = d.panel_at(*d.p(200, 200)), d.panel_at(*d.p(650, 200)), d.panel_at(*d.p(200, 420))
    d.label = "Save a layout"
    d.send_cmd("save-layout\tMy desktop")
    d.hold(1.5)
    d.label = "Move things about"
    for h, dx, dy in ((p, 40, 150), (m, 470, -300)):
        l, t, r, b = window_rect(h)
        g = (l + 100, t + int(d.s(14)))
        d.drag_title(h, g, (g[0] + int(dx * K), g[1] + int(dy * K)), 0.9)
        d.hold(0.3)
    d.label = "Bring it back"
    folder = os.path.join(d.data, "Bounds", "layouts")
    ids = [n for n in os.listdir(folder) if os.path.isdir(os.path.join(folder, n))]
    d.hold(0.4)
    d.send_cmd("restore-layout\t" + ids[0])
    dlg = None
    t0 = time.perf_counter()
    while not dlg and time.perf_counter() - t0 < 4:
        time.sleep(0.05)
        dlg = next((x for x in windows_of(d.proc.pid, "#32770") if user32.IsWindowVisible(x)), None)
    if dlg:
        l, t, r, b = window_rect(dlg)
        x, y = d.region[0] + (REGION_W - (r - l)) // 2, d.region[1] + (REGION_H - (b - t)) // 2
        user32.SetWindowPos(dlg, None, x, y, 0, 0, 0x1 | 0x4)
        time.sleep(0.3)
        d.next_shot = 0
        d.hold(0.7)
        spot = (x + (r - l) // 2, y + int((b - t) * 0.66))  # Restore without saving
        d.glide(*spot, 0.8)
        d.rings.append([*spot, time.perf_counter()])
        d.hold(0.2)
        user32.PostMessageW(dlg, 0x466, 1002, 0)  # TDM_CLICK_BUTTON
    d.hold(2.0)
    d.label = None
    d.glide(*d.p(880, 490), 0.6)
    d.hold(0.4)
    return d


def grid_still(name, tiles, cols, caption_h=40, pad=14):
    """Pictures with a caption under each, on a dark panel (for the README and the site)."""
    tw = max(im.width for im, _ in tiles)
    th = max(im.height for im, _ in tiles)
    rows = (len(tiles) + cols - 1) // cols
    out = Image.new("RGB", (cols * (tw + pad) + pad, rows * (th + caption_h + pad) + pad), (15, 17, 21))
    d = ImageDraw.Draw(out)
    for k, (im, cap) in enumerate(tiles):
        x = pad + (k % cols) * (tw + pad)
        y = pad + (k // cols) * (th + caption_h + pad)
        out.paste(im, (x, y))
        d.text((x + tw // 2, y + th + caption_h // 2), cap, font=lexend(20), anchor="mm", fill=(236, 238, 241))
    os.makedirs(STILLS, exist_ok=True)
    out.save(os.path.join(STILLS, f"{name}.png"), optimize=True)
    print(f"still {name}: {out.width}x{out.height}")


def grab(d, crop):
    """The filmed part as it is now, without the label."""
    label, d.label = d.label, None
    d.shot()
    pic = d.frames.pop()[1].crop(crop)
    d.label = label
    return pic


def around(d, h, top=-14, bottom=None, margin=14):
    l, t, r, b = window_rect(h)
    rx, ry = d.region
    bot = (b - ry + margin) if bottom is None else (t - ry + bottom)
    return (max(0, l - rx - margin), max(0, t - ry + top), min(REGION_W, r - rx + margin), min(REGION_H, bot))


def scene_tabstyles(exe):
    """The four tab styles, switched live on one tabbed bound."""
    ini = bound(1, "School", 180, 130, *cells(6, 2), "School", theme="glass") + bound(2, "Home", 180, 130, *cells(6, 2), "Home", theme="glass", tab=1)
    d = Demo(exe, "tab-styles", ini, settings="tab_style=3\n")
    d.start()
    h = d.panels()[0]
    tiles = []
    d.label = "Rounded"
    d.hold(0.5)
    for n, name in ((3, "Rounded"), (2, "Segmented"), (1, "Flat"), (0, "Menu Only")):
        d.set_setting("tab_style", n)
        d.label = name
        d.hold(0.9)
        crop = around(d, h, top=-12, bottom=128)
        if n:
            second = tab_spot(d, h, 1, 2)
            d.glide(*second, 0.6)
            d.click(*second, hold_after=0.7)
            tiles.append((grab(d, crop), name))
            first = tab_spot(d, h, 0, 2)
            d.glide(*first, 0.5)
            d.click(*first, hold_after=0.4)
        else:
            tiles.append((grab(d, crop), name + " (tabs are in the bound's menu)"))
            d.hold(0.8)
    d.glide(*d.p(890, 490), 0.6)
    grid_still("tab-styles", tiles, 2)
    return d


def scene_titlebar(exe):
    """A title bar that hides, and pops up from behind the bound when the pointer comes."""
    d = Demo(exe, "titlebar", bound(1, "Home", 180, 150, *cells(6, 2), "Home", theme="glass"), settings="titlebar=1\n", test=True)
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    inside, away = ((l + r) // 2, t + int(d.s(120))), (r + 100, b + 40)
    crop = around(d, h, top=-60, bottom=128, margin=16)
    tiles = []
    d.label = "Title bar: on mouseover"
    d.hold(1.0)
    tiles.append((grab(d, crop), "Hidden"))
    d.glide(*inside, 0.9)
    d.hold(1.2)
    tiles.append((grab(d, crop), "Pops up from behind the bound"))
    d.glide(*away, 0.8)
    d.hold(0.9)
    d.set_setting("titlebar", 2)
    d.label = "Title bar: never (Alt and drag moves it)"
    d.hold(0.9)
    d.glide(*inside, 0.9)
    d.hold(1.0)
    d.glide(*away, 0.8)
    d.hold(0.5)
    grid_still("title-bar", tiles, 2)
    return d


QUICK = (("2f6fe4", "Blue"), ("e8803a", "Orange"), ("3a9d5d", "Green"), ("d9549b", "Pink"), ("e0b83a", "Yellow"), ("f3f4f6", "White"))


def scene_colours(exe):
    """One colour sets the whole look."""
    d = Demo(exe, "colours", bound(1, "Work", 240, 140, *cells(5, 2), "Work"), quick=True)
    d.start()
    crop = around(d, d.panels()[0])
    tiles = []
    d.label = "One colour"
    d.hold(0.6)
    for code, name in QUICK:
        d.change(f"bound\t1\tset\ttheme\tcolour-{code}", name)
        d.hold(1.1)
        tiles.append((grab(d, crop), name))
    grid_still("quick-colours", tiles, 3)
    return d


def scene_resize(exe):
    """Resizing in whole icon cells, with the size beside the pointer."""
    d = Demo(exe, "resize", bound(1, "Apps", 140, 100, *cells(4, 2), "Apps"))
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    d.hold(0.6)
    d.drag_title(h, (r - 3, b - 3), (r + int(d.s(190)), b + int(d.s(95))), 2.0, still=("resize-readout", (130, 70, 780, 442)))
    d.hold(0.8)
    l, t, r, b = window_rect(h)
    d.drag_title(h, (r - 3, (t + b) // 2), (r - int(d.s(150)), (t + b) // 2), 1.4)
    d.hold(0.8)
    d.glide(*d.p(880, 490), 0.6)
    return d


def scene_dock(exe):
    """A bound put down on the taskbar rolls itself up and opens as the pointer comes."""
    d = Demo(exe, "dock", bound(1, "Work", 240, 130, *cells(4, 2), "Work", theme="night-city"), at="bottom")
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    wa = RECT()
    user32.SystemParametersInfoW(0x30, 0, ctypes.byref(wa), 0)  # SPI_GETWORKAREA
    d.hold(0.7)
    g = (l + 120, t + int(d.s(14)))
    d.drag_title(h, g, (g[0] + 60, wa.bottom - (b - t) + int(d.s(14)) - 2), 1.5)
    d.hold(0.4)
    d.glide(*d.p(890, 150), 0.7)  # the pointer leaves, and it rolls up
    d.hold(1.1)
    l, t, r, b = window_rect(h)
    d.glide(l + 200, t + int(d.s(10)), 0.8)
    d.hold(1.7)
    d.glide(*d.p(890, 150), 0.8)
    d.hold(1.0)
    return d


def scene_dropdown(exe):
    """A bound put against the top of the screen rolls itself up, and drops down with its label at the bottom."""
    d = Demo(exe, "dropdown", bound(1, "Home", 285, 200, *cells(4, 2), "Home", theme="fairy-lights"), at="top")
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    d.hold(0.7)
    g = (l + 120, t + int(d.s(14)))
    d.drag_title(h, g, (g[0] + 20, int(d.s(14)) + 1), 1.5)
    d.hold(0.4)
    d.glide(*d.p(800, 400), 0.7)  # the pointer leaves, and it rolls up
    d.hold(1.1)
    l, t, r, b = window_rect(h)
    d.glide(l + 170, t + int(d.s(10)), 0.8)
    d.hold(1.8)
    d.glide(*d.p(800, 400), 0.8)
    d.hold(1.0)
    return d


def scene_cursors(exe):
    """The cursors on a bound's title bar, drawn large (the title-text one is built by Bounds)."""
    N = 32
    ink = [[False] * N for _ in range(N)]

    def put(x, y):
        if 0 <= x < N and 0 <= y < N:
            ink[y][x] = True
    cx, cy = 9, 11
    for k in range(-6, 7):
        put(cx + k, cy)
        put(cx, cy + k)
    for dx, dy in ((0, -1), (0, 1), (-1, 0), (1, 0)):
        for step in range(4):
            for w in range(-step, step + 1):
                put(*((cx + w, cy + dy * (8 - step)) if dx == 0 else (cx + dx * (8 - step), cy + w)))
    for k in range(16):
        put(19 + k // 3, 19 - k)
    for y in range(4, 20):
        put(27, y)
    for x in range(24, 31):
        put(x, 4)
        put(x, 19)
    combo = Image.new("RGBA", (N, N), (0, 0, 0, 0))

    def on(x, y):
        return 0 <= x < N and 0 <= y < N and ink[y][x]
    for y in range(N):
        for x in range(N):
            if on(x, y):
                combo.putpixel((x, y), (0, 0, 0, 255))
            elif any(on(x + a, y + c) for a in (-1, 0, 1) for c in (-1, 0, 1)):
                combo.putpixel((x, y), (255, 255, 255, 255))

    def system(idc, size=32):
        user32.LoadCursorW.restype = W.HANDLE
        user32.LoadCursorW.argtypes = [W.HANDLE, ctypes.c_void_p]
        user32.DrawIconEx.argtypes = [W.HDC, ctypes.c_int, ctypes.c_int, W.HANDLE, ctypes.c_int, ctypes.c_int, W.UINT, W.HBRUSH, W.UINT]
        cur = user32.LoadCursorW(None, ctypes.c_void_p(idc))
        shots = []
        for bg in (0x00, 0xFF):  # the same cursor on black and on white gives its transparency
            screen = user32.GetDC(None)
            dc = gdi32.CreateCompatibleDC(screen)
            bi = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), size, -size, 1, 32, 0, 0, 0, 0, 0, 0)
            bits = ctypes.c_void_p()
            bmp = gdi32.CreateDIBSection(screen, ctypes.byref(bi), 0, ctypes.byref(bits), None, 0)
            old = gdi32.SelectObject(dc, bmp)
            ctypes.memset(bits, bg, size * size * 4)
            user32.DrawIconEx(dc, 0, 0, cur, size, size, 0, None, 3)  # DI_NORMAL
            gdi32.GdiFlush()
            shots.append(Image.frombuffer("RGBA", (size, size), ctypes.string_at(bits, size * size * 4), "raw", "BGRA", 0, 1).convert("RGB"))
            gdi32.SelectObject(dc, old)
            gdi32.DeleteObject(bmp)
            gdi32.DeleteDC(dc)
            user32.ReleaseDC(None, screen)
        on_black, on_white = shots
        res = Image.new("RGBA", (size, size))
        for y in range(size):
            for x in range(size):
                pb, pw = on_black.getpixel((x, y)), on_white.getpixel((x, y))
                alpha = max(0, min(255, 255 - (sum(pw) - sum(pb)) // 3))
                col = tuple(min(255, pb[i] * 255 // alpha) if alpha else 0 for i in range(3))
                res.putpixel((x, y), col + (alpha,))
        return res

    items = [(system(32646), "Title bar"), (combo, "Title text"), (system(32649), "Buttons"), (system(32512), "In a menu")]
    font = lexend(20)
    S, cell = 4, 200
    out = Image.new("RGB", (cell * len(items), 252), (28, 31, 38))
    dr = ImageDraw.Draw(out)
    for k, (im, cap) in enumerate(items):
        padded = Image.new("RGBA", (im.width + 16, im.height + 16), (0, 0, 0, 0))
        padded.paste(im, (8, 8))
        big = padded.resize((padded.width * S, padded.height * S), Image.NEAREST)
        x0 = k * cell + (cell - big.width) // 2
        out.paste(Image.new("RGB", big.size, (72, 110, 190)), (x0, 12))
        out.paste(big, (x0, 12), big)
        dr.text((k * cell + cell // 2, 12 + big.height + 22), cap, font=font, anchor="mm", fill=(236, 238, 241))
    os.makedirs(STILLS, exist_ok=True)
    path = os.path.join(STILLS, "cursors.png")
    out.save(path, optimize=True)
    print(f"still cursors: {out.width}x{out.height} -> {path}")
    return None


def scene_restore(exe):
    """The dialog that asks before a layout replaces the current one."""
    data = tempfile.mkdtemp(prefix="bounds-restore-")
    d = os.path.join(data, "Bounds")
    os.makedirs(d, exist_ok=True)
    open(os.path.join(d, "bounds.ini"), "w").write("")
    open(os.path.join(d, "settings.ini"), "w").write("intro_shown=1\nwelcomed=1\nseen_version=0.2.0\n")
    env = dict(os.environ, APPDATA=data, BOUNDS_MULTI="1", BOUNDS_TEST="1")
    proc = subprocess.Popen([exe], env=env)
    try:
        time.sleep(4.5)
        ctl = windows_of(proc.pid, "BoundsCtl")[0]

        def cmd(line):
            open(os.path.join(d, "commands.txt"), "a").write(line + "\n")
            user32.PostMessageW(ctl, WM_COMMANDS, 0, 0)
        cmd("save-layout\tMy desktop")
        time.sleep(4)
        ids = [n for n in os.listdir(os.path.join(d, "layouts")) if os.path.isdir(os.path.join(d, "layouts", n))]
        cmd("restore-layout\t" + ids[0])
        time.sleep(2)
        for h in windows_of(proc.pid, "#32770"):
            if user32.IsWindowVisible(h):
                l, t, r, b = window_rect(h)
                os.makedirs(STILLS, exist_ok=True)
                path = os.path.join(STILLS, "restore-dialog.png")
                # Without the see-through rim Windows keeps round a window for the pointer.
                seen = RECT()
                ctypes.windll.dwmapi.DwmGetWindowAttribute(h, 9, ctypes.byref(seen), ctypes.sizeof(seen))
                img = print_window(h, r - l, b - t).crop((seen.left - l + 1, seen.top - t + 1, seen.right - l - 1, seen.bottom - t - 1))
                img.save(path, optimize=True)
                print(f"still restore-dialog: {img.width}x{img.height}")
                break
    finally:
        proc.kill()
        shutil.rmtree(data, ignore_errors=True)
    return None


SCENES = {"welcome": scene_welcome, "create": scene_create, "fill": scene_fill, "gather": scene_gather, "sort": scene_sort,
          "widgets": scene_widgets, "playing": scene_playing, "photos": scene_photos, "order": scene_order, "names": scene_names, "search": scene_search, "several": scene_several, "opening": scene_opening,
          "rollup": scene_rollup, "dock": scene_dock, "dropdown": scene_dropdown, "tabs": scene_tabs, "tabstyles": scene_tabstyles,
          "titlebar": scene_titlebar, "portal": scene_portal, "snap": scene_snap, "resize": scene_resize, "layouts": scene_layouts,
          "hide": scene_hide, "themes": scene_themes, "decor": scene_decor, "fit": scene_fit, "colours": scene_colours,
          "cursors": scene_cursors, "restore": scene_restore}

if __name__ == "__main__":
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    args = sys.argv[1:]
    for key in OPTIONS:
        if f"--{key}" in args:
            k = args.index(f"--{key}")
            OPTIONS[key] = os.path.abspath(args[k + 1])
            del args[k:k + 2]
    exe = args[0]
    for name in args[1:] or list(SCENES):
        made = []
        orig_init = Demo.__init__

        def tracking_init(self, *a, **k):
            orig_init(self, *a, **k)
            made.append(self)

        Demo.__init__ = tracking_init
        try:
            d = SCENES[name](exe)
        finally:
            Demo.__init__ = orig_init
            for m in made:
                m.stop()
        if d:
            d.save(loop=not getattr(d, "once", False))
