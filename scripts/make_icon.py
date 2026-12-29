"""生成 UnzipLite 的图标资源。

设计含义：
- 带拉链的压缩包：UnzipLite 处理的压缩归档；
- 从拉链开口露出的文件：压缩包里被解出来的内容。
不使用箭头等通用下载符号，也不加入文件夹，让画面只表达「压缩包 + 文件」。

图标使用透明底、近方形构图、细描边。16–32 像素的窗口/任务栏小图标放大文件、
省略拉链细节，避免小尺寸下糊成一团；48 像素起显示完整拉链与滑块。
运行：python scripts/make_icon.py
依赖：Pillow
"""

from __future__ import annotations

import io
import math
import struct
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "crates" / "unzip-app" / "assets"
BLACK = (23, 23, 23, 255)
SIZES = (16, 20, 24, 32, 48, 64, 128, 256)


def _arc(cx: float, cy: float, radius: float, a0: float, a1: float, steps: int = 16):
    return [
        (
            cx + radius * math.cos(math.radians(a0 + (a1 - a0) * i / steps)),
            cy + radius * math.sin(math.radians(a0 + (a1 - a0) * i / steps)),
        )
        for i in range(steps + 1)
    ]


def _stroke(draw, scale, points, width, closed=False):
    pts = [(x * scale, y * scale) for x, y in points]
    w = max(1, round(width * scale))
    if closed:
        pts = pts + [pts[0]]
    draw.line(pts, fill=BLACK, width=w, joint="curve")
    radius = w / 2
    for x, y in pts:
        draw.ellipse((x - radius, y - radius, x + radius, y + radius), fill=BLACK)


def _rrect(draw, scale, x0, y0, x1, y1, radius, width):
    draw.rounded_rectangle(
        (x0 * scale, y0 * scale, x1 * scale, y1 * scale),
        radius=radius * scale,
        outline=BLACK,
        width=max(1, round(width * scale)),
    )


def _package_outline(x0, x1, y0, y1, radius, gap0, gap1):
    """压缩包外轮廓，顶部留出拉链开口 gap0..gap1。"""
    left = _arc(x0 + radius, y0 + radius, radius, 180, 270) + [(gap0, y0)]
    right = (
        [(gap1, y0), (x1 - radius, y0)]
        + _arc(x1 - radius, y0 + radius, radius, 270, 360)
        + [(x1, y1 - radius)]
        + _arc(x1 - radius, y1 - radius, radius, 0, 90)
        + [(x0 + radius, y1)]
        + _arc(x0 + radius, y1 - radius, radius, 90, 180)
        + [(x0, y0 + radius)]
    )
    return left, right


def _document_outline(x0, y0, x1, y1, fold, corner=8):
    """右上角折角的文件轮廓。"""
    pts = [(x0 + corner, y0), (x1 - fold, y0), (x1, y0 + fold), (x1, y1), (x0, y1), (x0, y0 + corner)]
    pts += _arc(x0 + corner, y0 + corner, corner, 180, 270, 8)
    return pts


def render_icon(size: int) -> Image.Image:
    supersample = 8
    canvas = Image.new("RGBA", (size * supersample, size * supersample), (0, 0, 0, 0))
    draw = ImageDraw.Draw(canvas)
    scale = canvas.width / 256.0

    # 大尺寸用细线（256 时约 4.9 像素）；小尺寸保证至少约 1 像素，避免发虚。
    if size <= 16:
        stroke_px = 1.0
    elif size <= 20:
        stroke_px = 1.1
    elif size <= 24:
        stroke_px = 1.25
    elif size <= 32:
        stroke_px = 1.55
    elif size <= 64:
        stroke_px = 1.5
    else:
        stroke_px = size * 0.019
    width = stroke_px / (size / 256.0)

    if size <= 32:
        # 小图标：放大文件、简化包体，不画拉链和滑块，避免糊成一团。
        x0, x1, y0, y1, radius = 38, 218, 100, 232, 30
        gap0, gap1 = 82, 174
        sx0, sx1, sy0, sy1, fold = 90, 166, 16, 120, 22
        show_file_lines = size >= 32
        show_zipper = False
    else:
        # 大图标：完整拉链压缩包 + 从中露出的文件。
        x0, x1, y0, y1, radius = 42, 214, 90, 232, 28
        gap0, gap1 = 92, 164
        sx0, sx1, sy0, sy1, fold = 98, 158, 22, 112, 16
        show_file_lines = True
        show_zipper = True

    left, right = _package_outline(x0, x1, y0, y1, radius, gap0, gap1)
    _stroke(draw, scale, left, width)
    _stroke(draw, scale, right, width)

    _stroke(draw, scale, _document_outline(sx0, sy0, sx1, sy1, fold), width, closed=True)
    _stroke(draw, scale, [(sx1 - fold, sy0), (sx1 - fold, sy0 + fold), (sx1, sy0 + fold)], width)
    if show_file_lines:
        line_width = max(width * 0.85, 1.0)
        _stroke(draw, scale, [(sx0 + 14, 66), (sx1 - 16, 66)], line_width)
        _stroke(draw, scale, [(sx0 + 14, 82), (sx1 - 24, 82)], line_width)

    if show_zipper:
        zx = 128
        _rrect(draw, scale, zx - 16, 110, zx + 16, 128, 5, width)
        _rrect(draw, scale, zx - 6, 128, zx + 6, 150, 4, width)
        tooth_width = max(width * 0.85, 1.15 / (size / 256.0))
        for i, y in enumerate((164, 178, 192, 206)):
            if i % 2 == 0:
                _stroke(draw, scale, [(zx - 12, y), (zx, y)], tooth_width)
            else:
                _stroke(draw, scale, [(zx, y), (zx + 12, y)], tooth_width)

    return canvas.resize((size, size), Image.LANCZOS)


def write_ico(frames: list[tuple[int, Image.Image]], path: Path) -> None:
    """把每个尺寸的 RGBA 帧作为 PNG 写进 ICO，保留针对小尺寸的单独优化。"""
    payloads: list[tuple[int, bytes]] = []
    for size, frame in frames:
        buf = io.BytesIO()
        frame.save(buf, format="PNG", optimize=True)
        payloads.append((size, buf.getvalue()))

    header = struct.pack("<HHH", 0, 1, len(payloads))
    offset = 6 + 16 * len(payloads)
    entries = []
    for size, data in payloads:
        dimension = 0 if size >= 256 else size
        entries.append(
            struct.pack(
                "<BBBBHHII",
                dimension,
                dimension,
                0,
                0,
                1,
                32,
                len(data),
                offset,
            )
        )
        offset += len(data)

    path.write_bytes(header + b"".join(entries) + b"".join(d for _, d in payloads))


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)
    frames = [(size, render_icon(size)) for size in SIZES]
    write_ico(frames, ASSETS / "icon.ico")

    preview = Image.new("RGBA", (256, 256), "white")
    preview.alpha_composite(frames[-1][1])
    preview.convert("RGB").save(ASSETS / "icon-preview.png", optimize=True)
    print(f"wrote {ASSETS / 'icon.ico'} ({', '.join(str(s) for s in SIZES)})")
    print(f"wrote {ASSETS / 'icon-preview.png'}")


if __name__ == "__main__":
    main()