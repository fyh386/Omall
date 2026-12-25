#!/usr/bin/env python3
"""隔离截图冒烟：用临时 APPDATA / USERPROFILE / 演示目录启动 omall，离屏截主窗并校验非空白。

仅依赖 Python 标准库，供本地与 CI 复用；不会读取真实用户配置与历史记录。
"""

import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from pathlib import Path

TARGET_SIZE = (1280, 840)
REG_KEYS = [
    r"Software\omall",
    r"Software\Classes\Applications\omall.exe",
    r"Software\Classes\omall.Image",
    r"Software\Classes\omall.Text",
    r"Software\Classes\omall.Markdown",
    r"Software\Classes\omall.Office",
    r"Software\Classes\omall.Archive",
    r"Software\Classes\omall.Media",
    r"Software\Classes\omall.Download",
    r"Software\Classes\OneSoft.Image",
    r"Software\Classes\OneSoft.Text",
    r"Software\Classes\OneSoft.Markdown",
    r"Software\Classes\OneSoft.Office",
    r"Software\Classes\OneSoft.Archive",
    r"Software\Classes\OneSoft.Media",
    r"Software\Classes\OneSoft.Download",
    r"Software\Classes\SystemFileAssociations",
    r"Software\RegisteredApplications",
]


def write_png(path: Path, width: int, height: int, pixel):
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        for x in range(width):
            r, g, b = pixel(x, y, width, height)
            raw.extend((r & 0xFF, g & 0xFF, b & 0xFF))

    def chunk(tag: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    path.write_bytes(
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 6))
        + chunk(b"IEND", b"")
    )


def prepare_demo(demo: Path) -> None:
    demo.mkdir(parents=True, exist_ok=True)
    write_png(
        demo / "demo-alpine.png",
        96,
        64,
        lambda x, y, w, h: (
            40 + x * 180 // w,
            70 + y * 120 // h,
            160 + x * 80 // w,
        ),
    )
    write_png(
        demo / "demo-card.png",
        64,
        64,
        lambda x, y, w, h: (
            230 - x * 120 // w,
            120 + y * 100 // h,
            90 + x * 130 // w,
        ),
    )
    (demo / "readme.md").write_text(
        "# omall demo\n\n- 文件管理\n- 图像查看\n- 快速预览\n",
        encoding="utf-8",
    )
    (demo / "notes.txt").write_text("omall screenshot smoke demo\n", encoding="utf-8")


def backup_registry(backup_dir: Path, env: dict) -> list[Path]:
    files: list[Path] = []
    for key in REG_KEYS:
        out = backup_dir / (key.replace("\\", "_") + ".reg")
        res = subprocess.run(
            ["reg", "export", "HKCU\\" + key, str(out), "/y"],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        if res.returncode == 0 and out.exists():
            files.append(out)
    return files


def restore_registry(files: list[Path]) -> None:
    for f in files:
        subprocess.run(
            ["reg", "import", str(f)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )


def run_windows(exe: Path, out_path: Path) -> int:
    user32 = ctypes.WinDLL("user32", use_last_error=True)
    gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)

    HWND = ctypes.c_void_p
    HDC = ctypes.c_void_p
    HBITMAP = ctypes.c_void_p

    user32.EnumWindows.argtypes = [ctypes.WINFUNCTYPE(ctypes.c_bool, HWND, wt.LPARAM), wt.LPARAM]
    user32.IsWindowVisible.argtypes = [HWND]
    user32.GetWindowThreadProcessId.argtypes = [HWND, ctypes.POINTER(wt.DWORD)]
    user32.GetWindowRect.argtypes = [HWND, ctypes.POINTER(wt.RECT)]
    user32.GetClientRect.argtypes = [HWND, ctypes.POINTER(wt.RECT)]
    user32.ClientToScreen.argtypes = [HWND, ctypes.POINTER(wt.POINT)]
    user32.SetWindowPos.argtypes = [HWND, HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_uint]
    user32.PrintWindow.argtypes = [HWND, HDC, ctypes.c_uint]
    user32.PrintWindow.restype = wt.BOOL
    user32.GetDC.argtypes = [HWND]
    user32.GetDC.restype = HDC
    user32.ReleaseDC.argtypes = [HWND, HDC]
    gdi32.CreateCompatibleDC.argtypes = [HDC]
    gdi32.CreateCompatibleDC.restype = HDC
    gdi32.CreateCompatibleBitmap.argtypes = [HDC, ctypes.c_int, ctypes.c_int]
    gdi32.CreateCompatibleBitmap.restype = HBITMAP
    gdi32.SelectObject.argtypes = [HDC, ctypes.c_void_p]
    gdi32.SelectObject.restype = ctypes.c_void_p
    gdi32.DeleteObject.argtypes = [ctypes.c_void_p]
    gdi32.DeleteDC.argtypes = [HDC]
    gdi32.GetDIBits.argtypes = [
        HDC,
        HBITMAP,
        ctypes.c_uint,
        ctypes.c_uint,
        ctypes.c_void_p,
        ctypes.c_void_p,
        ctypes.c_uint,
    ]

    class BITMAPINFOHEADER(ctypes.Structure):
        _fields_ = [
            ("biSize", wt.DWORD),
            ("biWidth", wt.LONG),
            ("biHeight", wt.LONG),
            ("biPlanes", wt.WORD),
            ("biBitCount", wt.WORD),
            ("biCompression", wt.DWORD),
            ("biSizeImage", wt.DWORD),
            ("biXPelsPerMeter", wt.LONG),
            ("biYPelsPerMeter", wt.LONG),
            ("biClrUsed", wt.DWORD),
            ("biClrImportant", wt.DWORD),
        ]

    class BITMAPINFO(ctypes.Structure):
        _fields_ = [("bmiHeader", BITMAPINFOHEADER), ("bmiColors", wt.DWORD * 3)]

    pid = None
    hwnd = None
    hdc_win = None
    hdc_mem = None
    hbmp = None
    temp_dir = Path(tempfile.mkdtemp(prefix="omall-smoke-"))
    reg_backup: list[Path] = []
    proc = None
    try:
        bin_dir = temp_dir / "bin"
        bin_dir.mkdir(parents=True)
        staged_exe = bin_dir / "omall.exe"
        shutil.copy2(exe, staged_exe)

        appdata = temp_dir / "profile"
        app_dir = appdata / "omall"
        app_dir.mkdir(parents=True)
        home = temp_dir / "Alex"
        for sub in ("Downloads", "Pictures", "Documents", "Desktop"):
            (home / sub).mkdir(parents=True)
        demo = home / "Pictures" / "Demo"
        prepare_demo(demo)

        prefs = {
            "theme": "git-hub-light",
            "files_last_dir": str(demo),
            "image_gallery_pinned": True,
            "layout": {"taskbar": {"enabled": False, "side": "bottom", "mode": "docked"}},
        }
        (app_dir / "settings.json").write_text(json.dumps(prefs, ensure_ascii=False), encoding="utf-8")

        env = os.environ.copy()
        env["APPDATA"] = str(appdata)
        env["USERPROFILE"] = str(home)
        env["USERNAME"] = f"omallsmoke_{os.getpid()}"
        env["OMALL_STARTUP_LOG"] = str(temp_dir / "startup.log")
        reg_dir = temp_dir / "reg"
        reg_dir.mkdir()
        reg_backup = backup_registry(reg_dir, env)

        proc = subprocess.Popen([str(staged_exe), str(demo)], env=env)
        pid = proc.pid

        found = []

        @ctypes.WINFUNCTYPE(ctypes.c_bool, HWND, wt.LPARAM)
        def enum_cb(h, _lparam):
            owner = wt.DWORD()
            user32.GetWindowThreadProcessId(h, ctypes.byref(owner))
            if owner.value == pid and user32.IsWindowVisible(h):
                rect = wt.RECT()
                user32.GetWindowRect(h, ctypes.byref(rect))
                if rect.right - rect.left >= 900 and rect.bottom - rect.top >= 500:
                    found.append(h)
            return True

        deadline = time.time() + 25
        while time.time() < deadline and not found:
            if proc.poll() is not None:
                raise RuntimeError(f"omall exited early with code {proc.returncode}")
            user32.EnumWindows(enum_cb, 0)
            if not found:
                time.sleep(0.15)
        if not found:
            raise RuntimeError("main window not found within 25s")
        hwnd = found[0]

        # 调整客户区到固定尺寸并移到屏幕外，避免抢占焦点/覆盖桌面
        rect = wt.RECT()
        user32.GetClientRect(hwnd, ctypes.byref(rect))
        cw, ch = rect.right - rect.left, rect.bottom - rect.top
        wr = wt.RECT()
        user32.GetWindowRect(hwnd, ctypes.byref(wr))
        dw = (wr.right - wr.left) - cw
        dh = (wr.bottom - wr.top) - ch
        user32.SetWindowPos(
            hwnd,
            None,
            -3200,
            -3200,
            TARGET_SIZE[0] + dw,
            TARGET_SIZE[1] + dh,
            0x0004 | 0x0010 | 0x0020,
        )
        time.sleep(2.8)

        cwr = wt.RECT()
        user32.GetClientRect(hwnd, ctypes.byref(cwr))
        width, height = cwr.right - cwr.left, cwr.bottom - cwr.top
        if (width, height) != TARGET_SIZE:
            raise RuntimeError(f"unexpected client size {width}x{height}, want {TARGET_SIZE[0]}x{TARGET_SIZE[1]}")

        hdc_win = user32.GetDC(hwnd)
        hdc_mem = gdi32.CreateCompatibleDC(hdc_win)
        hbmp = gdi32.CreateCompatibleBitmap(hdc_win, width, height)
        gdi32.SelectObject(hdc_mem, hbmp)
        ok = user32.PrintWindow(hwnd, hdc_mem, 2)
        if not ok:
            # 回退到窗口 DC 位块拷贝
            gdi32.BitBlt.argtypes = [HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, HDC, ctypes.c_int, ctypes.c_int, wt.DWORD]
            gdi32.BitBlt(hdc_mem, 0, 0, width, height, hdc_win, 0, 0, 0x00CC0020 | 0x40000000)

        bmi = BITMAPINFO()
        bmi.bmiHeader.biSize = ctypes.sizeof(BITMAPINFOHEADER)
        bmi.bmiHeader.biWidth = width
        bmi.bmiHeader.biHeight = -height
        bmi.bmiHeader.biPlanes = 1
        bmi.bmiHeader.biBitCount = 32
        bmi.bmiHeader.biCompression = 0
        buf = (ctypes.c_ubyte * (width * height * 4))()
        lines = gdi32.GetDIBits(hdc_mem, hbmp, 0, height, buf, ctypes.byref(bmi), 0)
        if lines != height:
            raise RuntimeError(f"GetDIBits read {lines}/{height} lines")

        raw = bytes(buf)
        non_bg = 0
        colors = set()
        for y in range(0, height, 4):
            row = y * width * 4
            for x in range(0, width, 4):
                i = row + x * 4
                b, g, r = raw[i], raw[i + 1], raw[i + 2]
                colors.add((r >> 3, g >> 3, b >> 3))
                if r < 235 or g < 235 or b < 235:
                    non_bg += 1
        if non_bg < 150 or len(colors) < 12:
            raise RuntimeError(f"captured screen looks blank: non_bg={non_bg}, colors={len(colors)}")

        out_path.parent.mkdir(parents=True, exist_ok=True)

        def pixel(x, y, w, h):
            i = (y * w + x) * 4
            return raw[i + 2], raw[i + 1], raw[i]

        write_png(out_path, width, height, pixel)
        print(
            f"[screenshot-smoke] PASS size={width}x{height} non_bg_samples={non_bg} colors={len(colors)} out={out_path}"
        )
        return 0
    finally:
        if proc is not None:
            try:
                proc.kill()
                proc.wait(timeout=5)
            except Exception:
                pass
        if hbmp:
            gdi32.DeleteObject(hbmp)
        if hdc_mem:
            gdi32.DeleteDC(hdc_mem)
        if hdc_win and hwnd:
            user32.ReleaseDC(hwnd, hdc_win)
        restore_registry(reg_backup)
        shutil.rmtree(temp_dir, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(description="omall isolated screenshot smoke")
    parser.add_argument("--exe", default="target/release/omall.exe")
    parser.add_argument("--out", default="screenshot_smoke.png")
    args = parser.parse_args()
    exe = Path(args.exe).resolve()
    if not exe.is_file():
        print(f"[screenshot-smoke] executable not found: {exe}", file=sys.stderr)
        return 2
    if sys.platform != "win32":
        print("[screenshot-smoke] Windows only, skipped")
        return 0
    try:
        return run_windows(exe, Path(args.out).resolve())
    except Exception as exc:
        print(f"[screenshot-smoke] FAIL: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
