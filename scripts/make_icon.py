"""生成 UnzipLite 的图标资源。

设计含义（延续原图标的文件夹 + 拉链 + 文件构图）：
- 文件夹与拉链：UnzipLite 的压缩包浏览和解压功能；
- 从右上角探出的文件：压缩包里被解出来的内容；
- 不使用箭头或下载符号，保留最初版最容易辨认的外形。

这次整理把轮廓改成更干净的矢量几何：统一细线宽、统一圆角；
小尺寸（16–32 像素）自动放大主体，并省略背面文件、文字行和拉链孔，
避免任务栏和标题栏里糊成一团。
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


def _bezier(p0, p1, p2, p3, steps: int = 14):
    points = []
    for i in range(steps + 1):
        t = i / steps
        u = 1 - t
        points.append(
            (
                u**3 * p0[0] + 3 * u**2 * t * p1[0] + 3 * u * t**2 * p2[0] + t**3 * p3[0],
                u**3 * p0[1] + 3 * u**2 * t * p1[1] + 3 * u * t**2 * p2[1] + t**3 * p3[1],
            )
        )
    return points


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


def _folder_path():
    """文件夹外轮廓：左侧圆角、顶部标签缺口、右侧圆弧转角（256 坐标系）。"""
    pts = []
    pts += _arc(58, 201, 20, 90, 180, 14)
    pts += [(38, 103)]
    pts += _arc(56, 103, 18, 180, 270, 14)
    pts += [(103, 85)]
    pts += _bezier((103, 85), (111, 85), (115, 90), (120, 96), 10)
    pts += _bezier((120, 96), (124, 101), (129, 104), (137, 104), 10)
    pts += [(184, 104)]
    pts += _arc(184, 125, 21, 270, 360, 16)
    pts += [(205, 201)]
    pts += _arc(185, 201, 20, 0, 90, 14)
    return pts


def _sheet_paths(width=64, height=92, radius=7, fold=14):
    """文件轮廓：左上圆角，右上折角外侧带小圆角；另返回折角内部折线。"""
    outline = [(0, radius)] + _arc(radius, radius, radius, 180, 270, 10) + [(width - fold, 0)]
    outline += _bezier((width - fold, 0), (width, fold), (width, fold), (width, fold + 3), 12)
    outline += [(width, height), (0, height), (0, radius)]
    flap = [(width - fold, 0), (width - fold, fold), (width - 3.0, fold)]
    return outline, flap


def _plain_sheet(width=60, height=92, radius=7):
    """后面那张纸的轮廓：四角圆角，不重复画折角，和前面带折角的文件区分开。"""
    pts = [(width - radius, 0)]
    pts += _arc(width - radius, radius, radius, 270, 360, 10)
    pts += [(width, height), (0, height), (0, radius)]
    pts += _arc(radius, radius, radius, 180, 270, 10)
    return pts


def _transform(points, degrees, tx, ty):
    rad = math.radians(degrees)
    c, s = math.cos(rad), math.sin(rad)
    return [(tx + x * c - y * s, ty + x * s + y * c) for x, y in points]


def render_icon(size: int) -> Image.Image:
    supersample = 8
    canvas = Image.new("RGBA", (size * supersample, size * supersample), (255, 255, 255, 255))
    draw = ImageDraw.Draw(canvas)
    scale = canvas.width / 256.0

    # 线宽：256 时约 4 像素；白底上稍微加粗，小尺寸仍保持清晰。
    if size <= 16:
        stroke_px = 1.05
    elif size <= 20:
        stroke_px = 1.12
    elif size <= 24:
        stroke_px = 1.24
    elif size <= 64:
        stroke_px = 1.42
    else:
        stroke_px = size * 0.0154
    width = stroke_px / (size / 256.0)

    # 小尺寸整体放大 7%，让文件夹和文件在窗口标题栏/任务栏里更醒目。
    zoom = 1.0 if size >= 48 else 1.07

    def fit(point):
        return (128 + (point[0] - 128) * zoom, 128 + (point[1] - 128) * zoom)

    folder = [fit(p) for p in _folder_path()]
    outline, flap = _sheet_paths()

    front = [fit(p) for p in _transform(outline, 18, 160, 40)]
    front_flap = [fit(p) for p in _transform(flap, 18, 160, 40)]
    # 后面一张纸稍微错开并倾一点角度，被前页遮挡后只露出顶边和左边的一小条。
    back = [fit(p) for p in _transform(_plain_sheet(60, 92, 7), 12, 135.5, 45.5)]

    # 文件先画在独立图层，再由文件夹轮廓遮挡住插入文件夹内的下半截。
    folder_polygon = [(x * scale, y * scale) for x, y in folder]
    front_polygon = [(x * scale, y * scale) for x, y in front]
    paper = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
    paper_draw = ImageDraw.Draw(paper)

    if size >= 32:
        back_layer = Image.new("RGBA", canvas.size, (0, 0, 0, 0))
        back_draw = ImageDraw.Draw(back_layer)
        _stroke(back_draw, scale, back, width, closed=True)
        # 后页也加上正文线，露出的左侧不再是一张空白纸。
        back_line_width = max(width * 0.74, 1.0)
        for x0, x1, y in ((11, 36, 21), (12, 34, 32), (11, 30, 43)):
            segment = [fit(p) for p in _transform([(x0, y), (x1, y)], 12, 135.5, 45.5)]
            _stroke(back_draw, scale, segment, back_line_width)
        back_draw.polygon(front_polygon, fill=(0, 0, 0, 0))
        back_draw.polygon(folder_polygon, fill=(0, 0, 0, 0))
        paper.alpha_composite(back_layer)

    _stroke(paper_draw, scale, front, width, closed=True)
    _stroke(paper_draw, scale, front_flap, width)

    if size >= 32:
        line_width = max(width * 0.78, 1.0)
        for x0, x1, y in ((14, 52, 31), (14, 47, 41), (14, 35, 51)):
            segment = [fit(p) for p in _transform([(x0, y), (x1, y)], 18, 160, 40)]
            _stroke(paper_draw, scale, segment, line_width)

    paper_draw.polygon(folder_polygon, fill=(0, 0, 0, 0))
    canvas.alpha_composite(paper)
    draw = ImageDraw.Draw(canvas)

    _stroke(draw, scale, folder, width, closed=True)

    # 中间的拉链缝与拉链头
    _stroke(draw, scale, [fit((122, 100.5)), fit((122, 166))], width)
    a, b = fit((111, 166)), fit((133, 184))
    _rrect(draw, scale, a[0], a[1], b[0], b[1], 6.5 * zoom, width)
    a, b = fit((115.5, 184)), fit((128.5, 212))
    _rrect(draw, scale, a[0], a[1], b[0], b[1], 6.2 * zoom, width)

    if size >= 64:
        hole_w = max(width * 0.56, 1.0)
        hr = 2.8
        hole_box = tuple(v * scale for v in (122 - hr, 198.5 - hr, 122 + hr, 198.5 + hr))
        draw.ellipse(hole_box, outline=BLACK, width=max(1, round(hole_w * scale)))

    # 白色底板切圆角，四角之外保持透明。
    mask = Image.new("L", canvas.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle(
        (0, 0, canvas.width - 1, canvas.height - 1), radius=46 * scale, fill=255
    )
    canvas.putalpha(mask)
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












