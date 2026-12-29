"""生成 UnzipLite 的图标资源。

设计含义：
- 文件夹：解压到文件夹，对应默认的「解压到单独的文件夹」；
- 拉链：压缩包 / 解压软件本身；
- 向下箭头：把内容从压缩包里解出来。

图标使用透明底、近方形构图、细描边。16–32 像素的窗口/任务栏小图标省略拉链，
只保留文件夹和箭头，避免小尺寸下糊成一团；48 像素起显示完整拉链细节。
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


def _folder_path():
    """文件夹外轮廓（256 坐标系）。顶部保留标签，其余转角圆角。"""
    x0, x1 = 34, 222
    y_top, y_tab, y_bottom = 76, 48, 216
    radius = 24
    pts = [(x0 + radius, y_bottom)]
    pts += _arc(x0 + radius, y_bottom - radius, radius, 90, 180)
    pts += [(x0, y_tab + 12)]
    pts += _arc(x0 + 12, y_tab + 12, 12, 180, 270)
    pts += [(x0 + 60, y_tab), (x0 + 78, y_top), (x1 - radius, y_top)]
    pts += _arc(x1 - radius, y_top + radius, radius, 270, 360)
    pts += [(x1, y_bottom - radius)]
    pts += _arc(x1 - radius, y_bottom - radius, radius, 0, 90)
    return pts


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
        stroke_px = 1.2
    elif size <= 32:
        stroke_px = 1.4
    elif size <= 64:
        stroke_px = 1.5
    else:
        stroke_px = size * 0.019
    width = stroke_px / (size / 256.0)

    _stroke(draw, scale, _folder_path(), width, closed=True)

    # 拉链：只有 48 像素及以上才画，小图标省略避免糊成一团。
    if size >= 48:
        zx = 96
        tooth_width = max(width * 0.8, 1.15 / (size / 256.0))
        for i, y in enumerate((92, 106, 120, 134)):
            if i % 2 == 0:
                _stroke(draw, scale, [(zx - 12, y), (zx, y)], tooth_width)
            else:
                _stroke(draw, scale, [(zx, y), (zx + 12, y)], tooth_width)
        _rrect(draw, scale, zx - 13, 144, zx + 13, 160, 5, width)
        _rrect(draw, scale, zx - 6, 160, zx + 6, 180, 5, width)

    # 解压出来的向下箭头
    ax = 168
    _stroke(draw, scale, [(ax, 90), (ax, 165)], width)
    _stroke(draw, scale, [(141, 145), (ax, 184), (195, 145)], width)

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