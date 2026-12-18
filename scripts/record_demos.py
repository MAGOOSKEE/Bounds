"""Record the looping demonstration GIFs of Bounds (assets/demos/*.gif) from the real desktop.

It runs a separate copy of Bounds with its own data folder, places its bounds in an empty part of
the desktop, and acts them out with window messages and a virtual pointer (BOUNDS_DEMO), so the
real mouse, windows and desktop icons are never touched. Each frame is the desktop window as
Windows draws it (PrintWindow with full content), which includes the bounds but not other apps.

    python scripts/record_demos.py <bounds.exe> [scene ...]

Scenes: welcome, fill, create, rollup, portal, tabs, snap, hide, themes, textures, tabstyles, titlebar,
colours, resize, dock, dropdown, cursors, restore (default: all). Some also leave a still in docs/images.
"""
import ctypes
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
gdi32.CreateCompatibleDC.restype = W.HDC
gdi32.CreateCompatibleDC.argtypes = [W.HDC]
gdi32.CreateDIBSection.argtypes = [W.HDC, ctypes.c_void_p, W.UINT, ctypes.c_void_p, W.HANDLE, W.DWORD]
gdi32.CreateDIBSection.restype = W.HBITMAP
gdi32.SelectObject.restype = W.HGDIOBJ
gdi32.SelectObject.argtypes = [W.HDC, W.HGDIOBJ]
gdi32.DeleteObject.argtypes = [W.HGDIOBJ]
gdi32.DeleteDC.argtypes = [W.HDC]

WM_APP = 0x8000
WM_BAND_START, WM_BAND_END = WM_APP + 5, WM_APP + 7
WM_QUICKHIDE = WM_APP + 9
WM_COMMANDS = WM_APP + 40
WM_DEMO_CURSOR = WM_APP + 50
WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK = 0x200, 0x201, 0x202, 0x203
WM_CHAR, WM_KEYDOWN = 0x102, 0x100
WM_MOUSELEAVE = 0x2A3

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "assets", "demos")
STILLS = os.path.join(ROOT, "docs", "images")
REGION_W, REGION_H = 800, 450
FPS = 20
# Scenes are written for a 960 x 540 area; positions and sizes scale to the real one.
K = REGION_W / 960
# Ordered (Bayer) dithering: smooth gradients that stay still from frame to frame, so the GIF
# stays small and does not shimmer.
DITHER = 5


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


def others_bounds(pid, desk):
    """Rectangles of bounds that belong to anyone else (the user's own Bounds), to keep clear of them."""
    out = []

    def cb(h, _):
        if class_of(h) in ("BoundsPanel", "BoundsDeco") and pid_of(h) != pid:
            out.append(window_rect(h))
        return True

    user32.EnumChildWindows(desk, EnumProc(cb), 0)
    return out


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


# The standard Windows arrow (white with a black edge), as two masks: drawn with pure white and
# pure black palette entries after colour reduction, so it always looks crisp and untinted.
ARROW = [(0, 0), (0, 17), (4, 13), (7, 20), (10, 19), (7, 12), (12, 12)]


def cursor_masks(scale=1.0):
    k = 1.55 * scale  # about the size of the real 32 px Windows pointer
    size = (int(14 * k) + 3, int(22 * k) + 3)
    pts = [(1 + x * k, 1 + y * k) for x, y in ARROW]
    edge = Image.new("L", size, 0)
    ImageDraw.Draw(edge).polygon(pts, fill=255)
    fill = Image.new("L", size, 0)
    inner = [(1 + x * k, 1 + y * k) for x, y in ARROW]
    # Shrink the shape a little for the white inside, leaving a black outline.
    cx = sum(p[0] for p in inner) / len(inner)
    cy = sum(p[1] for p in inner) / len(inner)
    inner = [(cx + (x - cx) * 0.78 + 0.6, cy + (y - cy) * 0.86 + 0.6) for x, y in inner]
    ImageDraw.Draw(fill).polygon(inner, fill=255)
    return edge, fill


class Demo:
    """One recording: a Bounds copy, a desktop region, a virtual pointer and the frames."""

    def __init__(self, exe, name, bounds_ini, settings="", folders=None, test=False, bottom=False, taskbar=False, quick=False, top=False):
        self.exe, self.name = exe, name
        # test: pointer hover stays until a "left" message (no leave tracking); bottom: record the bottom of
        # the screen; taskbar: draw a stand-in taskbar there; quick: write the quick-colour themes first.
        self.test, self.bottom, self.taskbar, self.quick, self.top = test, bottom, taskbar, quick, top
        self.label, self.over = None, None
        self.desk = user32.FindWindowW("Progman", None)
        self.data = tempfile.mkdtemp(prefix="bounds-demo-")
        os.makedirs(os.path.join(self.data, "Bounds"), exist_ok=True)
        self.files = os.path.join(self.data, "files")
        make_files(self.files)
        self.settings = "intro_shown=1\nhide_mode=2\nsnap=1\nreveal_hover=1\nroll_ms=220\n" + settings
        self.bounds_ini = bounds_ini
        self.frames, self.cursor, self.pressed, self.marquee, self.rings = [], None, False, None, []
        # Large captions faded in over a rectangle of the scene: (text, box, start time, cover colour from).
        self.captions = []
        # Icons drawn by the recorder (name -> [screen point, picture, strength]) and a drag picture.
        self.sprites = {}
        self.ghost = None
        self.proc = None
        self.dpi = 96

    # -- set-up
    def start(self):
        self.region = self.pick_region()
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
        env = dict(os.environ, APPDATA=self.data, BOUNDS_MULTI="1", BOUNDS_DEMO="1")
        if self.test:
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

    def pick_region(self):  # noqa: D401
        """An area of the primary screen clear of the user's own bounds (desktop icons sit at the left)."""
        taken = others_bounds(-1, self.desk)
        sw = user32.GetSystemMetrics(0)
        sh = user32.GetSystemMetrics(1)
        if self.bottom:  # the bottom of the screen, where the taskbar is
            return sw - REGION_W - 40, sh - REGION_H
        if self.top:  # the top edge of the screen
            return sw - REGION_W - 40, 0
        for rx in range(sw - REGION_W - 40, 300, -80):
            for ry in range(80, sh - REGION_H - 80, 60):
                if not any(not (rx + REGION_W < l or r < rx or ry + REGION_H < t or b < ry) for l, t, r, b in taken):
                    return rx, ry
        return sw - REGION_W - 40, 120

    def stop(self):
        if self.proc:
            self.proc.kill()
            self.proc.wait()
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
        t0 = time.perf_counter()
        while True:
            f = min(1.0, (time.perf_counter() - t0) / secs)
            e = f * f * (3 - 2 * f)
            cx, cy = x0 + (x - x0) * e, y0 + (y - y0) * e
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
            e = f * f * (3 - 2 * f)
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
        rx, ry = self.region
        dl, dt, dr, db = window_rect(self.desk)
        full = print_window(self.desk, dr - dl, db - dt)
        frame = full.crop((rx - dl, ry - dt, rx - dl + REGION_W, ry - dt + REGION_H)).convert("RGBA")
        # Bounds' own pop-up pieces are separate windows on top of the desktop.
        for cls, alpha in (("BoundsBand", 122), ("BoundsPop", 255), ("BoundsTip", 240)):
            for h in windows_of(self.proc.pid, cls):
                if not user32.IsWindowVisible(h):
                    continue
                l, t, r, b = window_rect(h)
                if r - l < 2 or b - t < 2:
                    continue
                img = print_window(h, r - l, b - t).convert("RGBA")
                mask = Image.new("L", img.size, alpha)
                if cls == "BoundsBand":
                    # The rectangle under the Create menu: translucent violet with a darker edge.
                    img = Image.new("RGBA", img.size, (70, 18, 150, 255))
                    ImageDraw.Draw(img).rectangle([1, 1, img.width - 2, img.height - 2], fill=(82, 34, 152, 255))
                    mask = Image.new("L", img.size, 0)
                    ImageDraw.Draw(mask).rounded_rectangle([0, 0, img.width - 1, img.height - 1], radius=3, fill=alpha)
                frame.paste(img, (l - rx, t - ry), mask)
        if self.taskbar:
            wa = RECT()
            user32.SystemParametersInfoW(0x30, 0, ctypes.byref(wa), 0)  # SPI_GETWORKAREA
            top = wa.bottom - ry
            bar = Image.new("RGBA", (REGION_W, REGION_H - top), (22, 24, 30, 235))
            frame.alpha_composite(bar, (0, top))
            bd = ImageDraw.Draw(frame)
            bd.line([(0, top), (REGION_W, top)], fill=(60, 64, 74, 255))
            cx0 = REGION_W // 2 - 90
            for k in range(6):
                bd.rounded_rectangle([cx0 + k * 32, top + 9, cx0 + k * 32 + 22, top + 31], radius=5, fill=(86, 92, 106, 255) if k else (59, 140, 255, 255))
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
        for (sx, sy), pic, _ in self.sprites.values():
            frame.alpha_composite(pic, (int(sx - rx - pic.width // 2), int(sy - ry - 34)))
        if self.ghost and self.cursor:
            pic, (ox, oy) = self.ghost
            frame.alpha_composite(pic, (int(self.cursor[0] - rx + ox), int(self.cursor[1] - ry + oy)))
        frame.alpha_composite(over)
        for text, box, t0 in self.captions:
            age = now - t0
            if age < 0:
                continue
            f = min(1.0, age / 0.6)
            f = f * f * (3 - 2 * f)
            l, t, r, b = [v - o for v, o in zip(box, (rx, ry, rx, ry))]
            size = int((b - t) * 0.36 * (0.85 + 0.15 * f))
            font = ImageFont.truetype(os.path.join(ROOT, "assets", "fonts", "Lexend-VariableFont_wght.ttf"), size)
            try:
                font.set_variation_by_axes([700])
            except Exception:
                pass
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
            font = ImageFont.truetype(os.path.join(ROOT, "assets", "fonts", "Lexend-VariableFont_wght.ttf"), 20)
            try:
                font.set_variation_by_axes([600])
            except Exception:
                pass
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
            edge, fill = cursor_masks(self.dpi / 96)
            at = (int(pos[0]), int(pos[1]))
            img.paste((0, 0, 0, 255), at, edge.point(lambda v: 255 if v > 110 else 0))
            img.paste((255, 255, 255, 255), at, fill.point(lambda v: 255 if v > 140 else 0))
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
        out = [(ImageChops.add(o, noise, 1.0, -128), c) for o, c in out]
        edge, fill = cursor_masks(self.dpi / 96)
        # One palette for the whole recording (so unchanged parts of a frame cost nothing), taken
        # from a sample of frames, plus pure white and black for the pointer.
        # Every frame, small, so colours that only appear briefly still get a place.
        small, seen = [], set()
        for o, _ in out:
            sm = o.resize((o.width // 3, o.height // 3), Image.BOX)
            key = sm.resize((24, 14)).tobytes()
            if key not in seen:  # distinct frames only, so a short scene weighs as much as a long one
                seen.add(key)
                small.append(sm)
        strip = Image.new("RGB", (small[0].width, small[0].height * len(small)))
        for k, o in enumerate(small):
            strip.paste(o, (0, k * o.height))
        base = strip.quantize(colors=254, method=Image.Quantize.MAXCOVERAGE, dither=Image.Dither.NONE)
        p = (base.getpalette() or [])[: 254 * 3]
        p += [0] * (254 * 3 - len(p)) + [255, 255, 255, 0, 0, 0]
        palimg = Image.new("P", (1, 1))
        palimg.putpalette(p)
        pal = []
        for img, c in out:
            q = img.quantize(palette=palimg, dither=Image.Dither.NONE)
            if c:
                at = (int(c[0]), int(c[1]))
                q.paste(255, at, edge.point(lambda v: 255 if v > 110 else 0))
                q.paste(254, at, fill.point(lambda v: 255 if v > 140 else 0))
            pal.append(q)
        path = os.path.join(OUT, f"{self.name}.gif")
        extra = {"loop": 0} if loop else {}
        pal[0].save(path, save_all=True, append_images=pal[1:], duration=int(1000 / FPS), optimize=True, disposal=1, **extra)
        print(f"{self.name}: {len(out)} frames, {os.path.getsize(path) // 1024} KB -> {path}")


def make_files(root):
    """A small, tidy set of files for the portals to show."""
    tree = {
        "Documents": ["Budget 2026.xlsx", "Trip plan.docx", "Notes.txt"],
        "Documents/Photos": ["Beach.jpg", "Mountains.jpg", "Birthday.jpg", "Garden.png"],
        "Documents/Music": ["Playlist.m3u", "Live set.mp3"],
        "Documents/Work": ["Report.pdf", "Slides.pptx"],
        "Games": ["Racing.url", "Puzzle.url", "Space.url", "Chess.url", "Cards.url"],
        "Music": ["Album one.mp3", "Album two.mp3", "Podcast.mp3"],
        "Videos": ["Holiday.mp4", "Concert.mp4"],
        "Work": ["Invoice.pdf", "Ideas.txt", "Plan.docx", "Data.csv"],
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


def bound(i, title, x, y, w, h, folder, theme="dark", **extra):
    keys = "".join(f"{k}={v}\n" for k, v in extra.items())
    return f"[bound {i}]\ntitle={title}\nx={x}\ny={y}\nw={w}\nh={h}\ntheme={theme}\nportal={{files}}\\{folder}\n{keys}"


# ---------------------------------------------------------------- scenes

def scene_create(exe):
    d = Demo(exe, "create", "")
    d.start()
    rx, ry = d.region
    a, b = d.p(180, 110), d.p(720, 400)
    d.hold(0.5)
    d.glide(*a, 0.6)
    d.pressed = True
    d.glide(*b, 1.2, marquee_from=a)
    d.pressed = False
    d.marquee = None
    user32.SendMessageW(d.ctl, WM_BAND_START, 0, pack(*a))
    user32.SendMessageW(d.ctl, WM_BAND_END, 1, pack(*b))
    d.hold(0.5)
    pops = windows_of(d.proc.pid, "BoundsPop")
    if pops:
        d.save_still("create-menu", crop=(60, 40, 800, 450))
        l, t, r, bt = window_rect(pops[0])
        row = (l + 60, t + (bt - t) // 4)
        d.glide(*row, 0.5)
        user32.SendMessageW(pops[0], WM_MOUSEMOVE, 0, pack(row[0] - l, row[1] - t))
        d.hold(0.4)
        d.rings.append([row[0], row[1], time.perf_counter()])
        user32.SendMessageW(pops[0], WM_LBUTTONUP, 0, pack(row[0] - l, row[1] - t))
    d.hold(0.9)
    # Name it: click the title, type.
    p = d.panels()
    if p:
        l, t, r, bt = window_rect(p[0])
        title = ((l + r) // 2, t + int(d.s(14)))
        d.glide(*title, 0.6)
        d.click(*title, hold_after=0.5)
        d.type_text("Games")
    d.hold(1.6)
    d.glide(rx + REGION_W - 80, ry + REGION_H - 60, 0.6)
    d.hold(0.3)
    d.stop()
    return d


def scene_welcome(exe):
    """Draw a bound; "Welcome!" appears in it, and the picture stays there."""
    d = Demo(exe, "welcome", "")
    d.once = True
    d.no_hint = True
    d.start()
    a, b = d.p(120, 80), d.p(840, 450)
    d.hold(0.5)
    d.glide(*a, 0.6)
    d.glide(*b, 1.3, marquee_from=a)
    d.marquee = None
    user32.SendMessageW(d.ctl, WM_BAND_START, 0, pack(*a))
    user32.SendMessageW(d.ctl, WM_BAND_END, 1, pack(*b))
    d.hold(0.5)
    pops = windows_of(d.proc.pid, "BoundsPop")
    if pops:
        l, t, r, bt = window_rect(pops[0])
        row = (l + 60, t + (bt - t) // 4)
        d.glide(*row, 0.5)
        user32.SendMessageW(pops[0], WM_MOUSEMOVE, 0, pack(row[0] - l, row[1] - t))
        d.hold(0.4)
        d.rings.append([row[0], row[1], time.perf_counter()])
        user32.SendMessageW(pops[0], WM_LBUTTONUP, 0, pack(row[0] - l, row[1] - t))
    d.hold(0.6)
    p = d.panels()
    if p:
        l, t, r, bt = window_rect(p[0])
        title = ((l + r) // 2, t + int(d.s(14)))
        d.glide(*title, 0.6)
        d.click(*title, hold_after=0.4)
        d.type_text("Bounds")
        d.hold(0.3)
        d.glide(d.region[0] + REGION_W - 70, d.region[1] + REGION_H - 40, 0.7)
        d.captions.append(("Welcome!", window_rect(p[0]), time.perf_counter()))
    d.hold(2.0)
    d.stop()
    return d


class SHFILEINFOW(ctypes.Structure):
    _fields_ = [("hIcon", W.HICON), ("iIcon", ctypes.c_int), ("dwAttributes", W.DWORD), ("szDisplayName", W.WCHAR * 260), ("szTypeName", W.WCHAR * 80)]


def shell_icon(path, size=48):
    """A file's own icon as Explorer shows it on the desktop (from the system image list)."""
    shell32 = ctypes.WinDLL("shell32")
    shell32.SHGetFileInfoW.argtypes = [W.LPCWSTR, W.DWORD, ctypes.c_void_p, W.UINT, W.UINT]
    shell32.SHGetFileInfoW.restype = ctypes.c_void_p
    sfi = SHFILEINFOW()
    # By file type (SHGFI_USEFILEATTRIBUTES), the way Explorer picks the icon for a name like this.
    shell32.SHGetFileInfoW(path, 0x80, ctypes.byref(sfi), ctypes.sizeof(sfi), 0x4000 | 0x10)  # SHGFI_SYSICONINDEX
    # IID_IImageList {46EB5926-582E-4017-9FDF-E8998DAA0950}
    import uuid
    iid = (ctypes.c_byte * 16).from_buffer_copy(uuid.UUID("46EB5926-582E-4017-9FDF-E8998DAA0950").bytes_le)
    ptr = ctypes.c_void_p()
    shell32.SHGetImageList(2, ctypes.byref(iid), ctypes.byref(ptr))  # SHIL_EXTRALARGE (48 px)
    vtbl = ctypes.cast(ptr, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p)))[0]
    get_icon = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, ctypes.c_int, ctypes.c_uint, ctypes.POINTER(W.HICON))(vtbl[10])
    hicon = W.HICON()
    get_icon(ptr, sfi.iIcon, 1, ctypes.byref(hicon))  # ILD_TRANSPARENT
    screen = user32.GetDC(None)
    dc = gdi32.CreateCompatibleDC(screen)
    bi = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), size, -size, 1, 32, 0, 0, 0, 0, 0, 0)
    bits = ctypes.c_void_p()
    bmp = gdi32.CreateDIBSection(screen, ctypes.byref(bi), 0, ctypes.byref(bits), None, 0)
    old = gdi32.SelectObject(dc, bmp)
    user32.DrawIconEx.argtypes = [W.HDC, ctypes.c_int, ctypes.c_int, W.HICON, ctypes.c_int, ctypes.c_int, W.UINT, W.HBRUSH, W.UINT]
    user32.DrawIconEx(dc, 0, 0, hicon, size, size, 0, None, 3)  # DI_NORMAL
    gdi32.GdiFlush()
    buf = ctypes.string_at(bits, size * size * 4)
    gdi32.SelectObject(dc, old)
    gdi32.DeleteObject(bmp)
    gdi32.DeleteDC(dc)
    user32.ReleaseDC(None, screen)
    user32.DestroyIcon(hicon)
    im = Image.frombuffer("RGBA", (size, size), buf, "raw", "BGRA", 0, 1)
    # The bitmap is premultiplied; undo that for PIL.
    px = [(min(255, r * 255 // a) if a else 0, min(255, g * 255 // a) if a else 0, min(255, b * 255 // a) if a else 0, a) for r, g, b, a in im.get_flattened_data()]
    out = Image.new("RGBA", (size, size))
    out.putdata(px)
    return out


def desktop_icon(icon, label, selected=False):
    """A desktop icon the way Explorer draws it: the picture, and a white name with a shadow."""
    w, h = 76, 74
    im = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    if selected:
        d.rectangle([0, 0, w - 1, h - 1], fill=(120, 170, 255, 70), outline=(150, 190, 255, 150))
    im.alpha_composite(icon, ((w - icon.width) // 2, 4))
    font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 12)
    d.text((w // 2 + 1, 58), label, font=font, anchor="mm", fill=(0, 0, 0, 200))
    d.text((w // 2, 57), label, font=font, anchor="mm", fill=(255, 255, 255, 255))
    return im


def scene_fill(exe):
    """Drag icons from the desktop into a bound."""
    d = Demo(exe, "fill", bound(1, "Work", 360, 90, 480, 300, "Inbox"))
    d.start()
    inbox = os.path.join(d.files, "Inbox")
    os.makedirs(inbox, exist_ok=True)
    for n in ("Budget 2026.xlsx", "Report.pdf"):
        open(os.path.join(inbox, n), "w").write("demo\n")
    d.send_cmd("bound\t1\tset\texplore\t0")
    d.hold(0.6)
    files = [("Notes.txt", d.p(90, 110)), ("Letter.docx", d.p(90, 230))]
    icons = {}
    for name, _ in files:
        tmp = os.path.join(d.data, name)
        if name.endswith(".jpg"):
            Image.new("RGB", (8, 8), (90, 150, 220)).save(tmp)
        else:
            open(tmp, "w").write("demo\n")
        icons[name] = shell_icon(tmp)
    # The icons on the desktop are drawn by the recorder; they "land" in the bound as real files.
    d.sprites = {name: [pos, desktop_icon(icons[name], name), 1.0] for name, pos in files}
    rx, ry = d.region
    p = d.panels()[0]
    l, t, r, b = window_rect(p)
    for k, (name, pos) in enumerate(files):
        grab = (pos[0] + 2, pos[1] - 12)
        d.glide(*grab, 0.6)
        d.sprites[name][1] = desktop_icon(icons[name], name, selected=True)
        d.rings.append([grab[0], grab[1], time.perf_counter()])
        d.hold(0.15)
        drop = (l + 120 + 80 * k, t + 160)
        ghost = desktop_icon(icons[name], name)
        ghost.putalpha(ghost.getchannel("A").point(lambda v: v * 0.6))
        d.ghost = (ghost, (-38, -24))
        d.glide(*drop, 1.0)
        d.ghost = None
        del d.sprites[name]
        open(os.path.join(inbox, name), "w").write("demo\n")
        d.send_cmd("bound\t1\tset\texplore\t0")
        d.hold(0.9)
    d.glide(rx + REGION_W - 70, ry + REGION_H - 40, 0.7)
    d.hold(0.8)
    d.stop()
    return d


def scene_rollup(exe):
    d = Demo(exe, "rollup", bound(1, "Tools", 280, 110, 420, 300, "Work"))
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    title = (l + 90, t + int(d.s(14)))
    d.hold(0.4)
    d.glide(*title, 0.7)
    d.click(*title, double=True, hold_after=0.6)  # roll up
    d.glide(r + 140, b + 60, 0.6)
    d.hold(0.6)
    d.glide(l + 150, t + int(d.s(14)), 0.7)  # hover: it opens
    d.hold(1.3)
    d.glide(r + 140, t - 20, 0.6)  # leave: it closes
    d.hold(0.8)
    d.glide(*title, 0.6)
    d.click(*title, double=True, hold_after=0.9)  # roll it back down
    d.glide(r + 140, b + 60, 0.6)
    d.stop()
    return d


def scene_portal(exe):
    d = Demo(exe, "portal", bound(1, "Documents", 240, 100, 480, 300, "Documents", explore=1))
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    sp = user32.SendMessageW(listview(), 0x1033, 0, 0)  # LVM_GETITEMSPACING
    cw = (sp & 0xFFFF) or 75
    # Folders come first: Music, Photos, Work.
    item = lambda i: (l + int(d.s(6)) + cw * i + cw // 2, t + int(d.s(28 + 6 + 24)))
    d.hold(0.4)
    d.glide(*item(1), 0.8)
    d.click(*item(1), double=True, hold_after=1.6)
    up = (l + int(d.s(39)), t + int(d.s(14)))
    d.glide(*up, 0.7)
    d.click(*up, hold_after=1.0)
    d.glide(*item(2), 0.6)
    d.click(*item(2), double=True, hold_after=1.4)
    d.glide(*up, 0.6)
    d.click(*up, hold_after=0.8)
    d.glide(r + 100, b + 60, 0.6)
    d.stop()
    return d


def scene_tabs(exe):
    d = Demo(exe, "tabs", bound(1, "Music", 120, 120, 360, 260, "Music") + bound(2, "Videos", 560, 160, 320, 240, "Videos"))
    d.start()
    a = d.panel_at(*d.p(200, 200))
    v = d.panel_at(*d.p(700, 250))
    d.hold(0.4)
    al, at, ar, ab = window_rect(a)
    vl, vt, vr, vb = window_rect(v)
    d.drag_title(v, (vr - 60, vt + int(d.s(14))), (al + 160, at + int(d.s(14))), 1.3)
    d.hold(0.8)
    tab = lambda i: (al + int(d.s(32)) + int(d.s(150)) * i + int(d.s(70)), at + int(d.s(15)))
    d.glide(*tab(1), 0.6)
    d.click(*tab(1), hold_after=1.0)
    d.glide(*tab(0), 0.6)
    d.click(*tab(0), hold_after=1.0)
    d.glide(ar + 80, ab + 40, 0.6)
    d.stop()
    return d


def scene_snap(exe):
    d = Demo(exe, "snap", bound(1, "Work", 120, 120, 300, 240, "Work") + bound(2, "Games", 560, 220, 300, 220, "Games"))
    d.start()
    a = d.panel_at(*d.p(200, 200))
    g = d.panel_at(*d.p(650, 300))
    al, at, ar, ab = window_rect(a)
    gl, gt, gr, gb = window_rect(g)
    d.hold(0.4)
    grab = (gr - 50, gt + int(d.s(14)))
    # Near the first bound: it lines up with its top and keeps the usual gap.
    d.drag_title(g, grab, (grab[0] - (gl - ar) + 22, grab[1] - (gt - at) + 9), 1.3)
    d.hold(1.2)
    gl2, gt2, _, _ = window_rect(g)
    d.drag_title(g, (gl2 + (grab[0] - gl), gt2 + int(d.s(14))), grab, 1.1)
    d.hold(0.6)
    d.stop()
    return d


def scene_hide(exe):
    d = Demo(exe, "hide", bound(1, "Apps", 100, 100, 340, 240, "Games") + bound(2, "Notes", 480, 140, 320, 200, "Work"))
    d.start()
    rx, ry = d.region
    spot = d.p(760, 430)
    d.hold(0.5)
    d.glide(*spot, 0.6)
    for _ in range(2):
        d.rings.append([spot[0], spot[1], time.perf_counter()])
        d.hold(0.12)
    user32.PostMessageW(d.ctl, WM_QUICKHIDE, 0, 0)
    d.hold(1.6)
    for _ in range(2):
        d.rings.append([spot[0], spot[1], time.perf_counter()])
        d.hold(0.12)
    user32.PostMessageW(d.ctl, WM_QUICKHIDE, 0, 0)
    d.hold(1.2)
    d.stop()
    return d


def scene_themes(exe, name="themes", order=("dark", "glass", "light", "sunset", "midnight", "paper")):
    d = Demo(exe, name, bound(1, "Shortcuts", 230, 140, 500, 300, "Games", theme=order[0]))
    d.start()
    d.hold(0.9)
    for th in order[1:] + order[:1]:
        d.send_cmd(f"bound\t1\tset\ttheme\t{th}")
        d.hold(1.1 if len(order) > 2 else 1.8)
    d.stop()
    return d


def scene_textures(exe):
    return scene_themes(exe, "textures", ("garden", "burnout"))


# ---------------------------------------------------------------- scenes for the newer features

def grid_still(name, tiles, cols, tile_w=None, caption_h=40, pad=14):
    """Pictures with a caption under each, on a dark panel (for the README)."""
    font = ImageFont.truetype(os.path.join(ROOT, "assets", "fonts", "Lexend-VariableFont_wght.ttf"), 20)
    try:
        font.set_variation_by_axes([600])
    except Exception:
        pass
    tw = max(im.width for im, _ in tiles)
    th = max(im.height for im, _ in tiles)
    rows = (len(tiles) + cols - 1) // cols
    out = Image.new("RGB", (cols * (tw + pad) + pad, rows * (th + caption_h + pad) + pad), (15, 17, 21))
    d = ImageDraw.Draw(out)
    for k, (im, cap) in enumerate(tiles):
        x = pad + (k % cols) * (tw + pad)
        y = pad + (k // cols) * (th + caption_h + pad)
        out.paste(im, (x, y))
        d.text((x + tw // 2, y + th + caption_h // 2), cap, font=font, anchor="mm", fill=(236, 238, 241))
    os.makedirs(STILLS, exist_ok=True)
    path = os.path.join(STILLS, f"{name}.png")
    out.save(path, optimize=True)
    print(f"still {name}: {out.width}x{out.height} -> {path}")


def grab(d, crop):
    d.shot()
    return d.frames[-1][1].crop(crop)


def around(d, h, top=-14, bottom=None, margin=14):
    l, t, r, b = window_rect(h)
    rx, ry = d.region
    bot = (b - ry + margin) if bottom is None else (t - ry + bottom)
    return (max(0, l - rx - margin), max(0, t - ry + top), min(REGION_W, r - rx + margin), min(REGION_H, bot))


def scene_tabstyles(exe):
    """The four tab styles, switched live on one tabbed bound."""
    ini = bound(1, "Music", 150, 110, 660, 330, "Music") + bound(2, "Videos", 150, 110, 660, 330, "Videos", tab=1)
    d = Demo(exe, "tab-styles", ini, settings="tab_style=3\n")
    d.start()
    h = d.panels()[0]
    tiles = []
    d.hold(0.5)
    for n, name in ((3, "Rounded"), (2, "Segmented"), (1, "Flat"), (0, "Menu Only")):
        d.set_setting("tab_style", n)
        d.label = f"Tab style: {name}"
        d.hold(0.9)
        l, t, r, b = window_rect(h)
        crop = (max(0, l - d.region[0] - 14), max(0, t - d.region[1] - 12), min(REGION_W, r - d.region[0] + 14), min(REGION_H, t - d.region[1] + 128))
        if n:
            w = min((r - l - 2 * d.s(36)) / 2, d.s(170))
            c = (l + r) / 2
            first, second = (int(c - w / 2), t + int(d.s(16))), (int(c + w / 2), t + int(d.s(16)))
            d.glide(*second, 0.6)
            d.click(*second, hold_after=0.7)
            d.label = None
            tiles.append((grab(d, crop), name))
            d.label = f"Tab style: {name}"
            d.glide(*first, 0.5)
            d.click(*first, hold_after=0.4)
        else:
            d.label = None
            tiles.append((grab(d, crop), name + " (tabs are in the bound's menu)"))
            d.label = f"Tab style: {name}"
            d.hold(0.8)
    d.glide(window_rect(h)[2] + 100, window_rect(h)[3] + 60, 0.6)
    grid_still("tab-styles", tiles, 2)
    d.stop()
    return d


def scene_titlebar(exe):
    """A title bar that hides, and pops up from behind the bound when the pointer comes."""
    d = Demo(exe, "titlebar", bound(1, "Documents", 190, 150, 580, 300, "Documents"), settings="titlebar=1\n", test=True)
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    inside, away = ((l + r) // 2, t + int(d.s(120))), (r + 130, b + 60)
    crop = around(d, h, top=-60, bottom=170, margin=16)
    tiles = []
    d.label = "Title bar: on mouseover"
    d.hold(1.1)
    d.label = None
    tiles.append((grab(d, crop), "Hidden"))
    d.label = "Title bar: on mouseover"
    d.glide(*inside, 0.9)
    d.hold(1.3)
    d.label = None
    tiles.append((grab(d, crop), "Pops up from behind the bound"))
    d.label = "Title bar: on mouseover"
    d.glide(*away, 0.8)
    d.hold(1.0)
    d.set_setting("titlebar", 2)
    d.label = "Title bar: never (hold Alt and drag to move)"
    d.hold(1.1)
    d.glide(*inside, 0.9)
    d.hold(1.2)
    d.glide(*away, 0.8)
    d.hold(0.6)
    grid_still("title-bar", tiles, 2)
    d.stop()
    return d


QUICK = (("2f6fe4", "Blue"), ("e8803a", "Orange"), ("3a9d5d", "Green"), ("d9549b", "Pink"), ("e0b83a", "Yellow"), ("f3f4f6", "White"))


def scene_colours(exe):
    """One colour sets the whole look."""
    d = Demo(exe, "colours", bound(1, "Work", 250, 120, 460, 290, "Work"), quick=True)
    d.start()
    h = d.panels()[0]
    crop = around(d, h)
    tiles = []
    d.hold(0.7)
    for code, name in QUICK:
        d.send_cmd(f"bound\t1\tset\ttheme\tcolour-{code}")
        d.label = f"Colour: {name}"
        d.hold(1.1)
        d.label = None
        tiles.append((grab(d, crop), name))
        d.label = f"Colour: {name}"
    d.send_cmd("bound\t1\tset\ttheme\tdark")
    d.label = None
    d.hold(0.8)
    grid_still("quick-colours", tiles, 3)
    d.stop()
    return d


def scene_resize(exe):
    """Resizing in whole and half icon cells, with the size beside the pointer."""
    d = Demo(exe, "resize", bound(1, "Work", 240, 130, 330, 220, "Work"))
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    d.hold(0.6)
    d.drag_title(h, (r - 3, b - 3), (r + int(d.s(190)), b + int(d.s(70))), 2.0, still=("resize-readout", (130, 70, 780, 442)))
    d.hold(0.9)
    l, t, r, b = window_rect(h)
    d.drag_title(h, (r - 3, (t + b) // 2), (r - int(d.s(110)), (t + b) // 2), 1.4)
    d.hold(0.9)
    d.stop()
    return d


def scene_dock(exe):
    """A bound put down on the taskbar rolls itself up and opens as the pointer comes."""
    d = Demo(exe, "dock", bound(1, "Games", 230, 60, 420, 240, "Games"), bottom=True, taskbar=True)
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    wa = RECT()
    user32.SystemParametersInfoW(0x30, 0, ctypes.byref(wa), 0)  # SPI_GETWORKAREA
    d.label = "Put it on the taskbar and it rolls up"
    d.hold(0.7)
    grab_pt = (l + 120, t + int(d.s(14)))
    d.drag_title(h, grab_pt, (grab_pt[0] + 150, wa.bottom - (b - t) + int(d.s(14)) - 2), 1.5)
    d.hold(1.3)
    l, t, r, b = window_rect(h)
    d.glide(l + 170, t + int(d.s(10)), 0.8)
    d.hold(1.6)
    d.glide(r + 130, t - 140, 0.8)
    d.hold(1.2)
    d.stop()
    return d


def scene_dropdown(exe):
    """A bound put against the top of the screen rolls itself up, and drops down with its label at the bottom."""
    d = Demo(exe, "dropdown", bound(1, "Games", 420, 140, 420, 240, "Games"), top=True)
    d.start()
    h = d.panels()[0]
    l, t, r, b = window_rect(h)
    d.label = "Put it at the top and it rolls up"
    d.hold(0.7)
    grab_pt = (l + 120, t + int(d.s(14)))
    d.drag_title(h, grab_pt, (grab_pt[0] + 40, int(d.s(14)) + 1), 1.5)
    d.hold(1.3)
    l, t, r, b = window_rect(h)
    d.label = "It drops down, label at the bottom"
    d.glide(l + 170, t + int(d.s(10)), 0.8)
    d.hold(1.8)
    d.glide(l + 40, t + 330, 0.8)
    d.hold(1.2)
    d.stop()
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
    font = ImageFont.truetype(os.path.join(ROOT, "assets", "fonts", "Lexend-VariableFont_wght.ttf"), 20)
    try:
        font.set_variation_by_axes([600])
    except Exception:
        pass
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
                print_window(h, r - l, b - t).save(path, optimize=True)
                print(f"still restore-dialog: {r - l}x{b - t} -> {path}")
                break
    finally:
        proc.kill()
        shutil.rmtree(data, ignore_errors=True)
    return None


def listview():
    desk = user32.FindWindowW("Progman", None)
    dv = user32.FindWindowExW(desk, None, "SHELLDLL_DefView", None)
    return user32.FindWindowExW(dv, None, "SysListView32", None)


SCENES = {"welcome": scene_welcome, "fill": scene_fill, "create": scene_create, "rollup": scene_rollup, "portal": scene_portal, "tabs": scene_tabs, "snap": scene_snap, "hide": scene_hide, "themes": scene_themes, "textures": scene_textures,
          "tabstyles": scene_tabstyles, "titlebar": scene_titlebar, "colours": scene_colours, "resize": scene_resize, "dock": scene_dock, "dropdown": scene_dropdown, "cursors": scene_cursors, "restore": scene_restore}

if __name__ == "__main__":
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    exe = sys.argv[1]
    for name in sys.argv[2:] or list(SCENES):
        made = []
        orig_init = Demo.__init__

        def tracking_init(self, *a, **k):
            orig_init(self, *a, **k)
            made.append(self)

        Demo.__init__ = tracking_init
        try:
            d = SCENES[name](exe)
            if d:
                d.save(loop=not getattr(d, "once", False))
        finally:
            Demo.__init__ = orig_init
            for m in made:
                m.stop()
