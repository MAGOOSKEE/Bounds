"""Record the looping demonstration GIFs of Bounds (assets/demos/*.gif) from the real desktop.

It runs a separate copy of Bounds with its own data folder, places its bounds in an empty part of
the desktop, and acts them out with window messages and a virtual pointer (BOUNDS_DEMO), so the
real mouse, windows and desktop icons are never touched. Each frame is the desktop window as
Windows draws it (PrintWindow with full content), which includes the bounds but not other apps.

    python scripts/record_demos.py <bounds.exe> [scene ...]

Scenes: create, rollup, portal, tabs, snap, hide, themes, textures (default: all).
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

    def __init__(self, exe, name, bounds_ini, settings="", folders=None):
        self.exe, self.name = exe, name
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

    def move(self, x, y, drag=False):
        self.cursor = (x, y)
        user32.PostMessageW(self.ctl, WM_DEMO_CURSOR, 0, pack(x, y))
        h = self.panel_at(x, y)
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

    def drag_title(self, h, grab, to, secs=1.0):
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
        for cls, alpha in (("BoundsBand", 110), ("BoundsPop", 255)):
            for h in windows_of(self.proc.pid, cls):
                if not user32.IsWindowVisible(h):
                    continue
                l, t, r, b = window_rect(h)
                if r - l < 2 or b - t < 2:
                    continue
                img = print_window(h, r - l, b - t).convert("RGBA")
                if cls == "BoundsBand":
                    img = Image.new("RGBA", img.size, (59, 140, 255, 255))
                mask = Image.new("L", img.size, alpha)
                if cls == "BoundsPop":
                    mask = Image.new("L", img.size, 0)
                    ImageDraw.Draw(mask).rounded_rectangle([0, 0, img.width - 1, img.height - 1], radius=7, fill=255)
                frame.paste(img, (l - rx, t - ry), mask)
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
        pos = (self.cursor[0] - rx, self.cursor[1] - ry) if self.cursor else None
        self.frames.append((time.perf_counter(), frame.convert("RGB"), pos))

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


def listview():
    desk = user32.FindWindowW("Progman", None)
    dv = user32.FindWindowExW(desk, None, "SHELLDLL_DefView", None)
    return user32.FindWindowExW(dv, None, "SysListView32", None)


SCENES = {"welcome": scene_welcome, "fill": scene_fill, "create": scene_create, "rollup": scene_rollup, "portal": scene_portal, "tabs": scene_tabs, "snap": scene_snap, "hide": scene_hide, "themes": scene_themes, "textures": scene_textures}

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
            d.save(loop=not getattr(d, "once", False))
        finally:
            Demo.__init__ = orig_init
            for m in made:
                m.stop()
