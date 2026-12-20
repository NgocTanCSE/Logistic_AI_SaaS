#!/usr/bin/env python3
# Copyright 2026 SmartLogi contributors

# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at

#     http://www.apache.org/licenses/LICENSE-2.0

# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.


"""Sinh icon PWA cho app tài xế, đúng ngôn ngữ thị giác SmartLogi.

paper #f6f9f6, ink #0c0f0e, teal #3f6f63. Không gradient, không đổ bóng.
"""
import pathlib

from PIL import Image, ImageDraw, ImageFont

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "crates" / "driver"

PAPER = (246, 249, 246)
INK = (12, 15, 14)
TEAL = (63, 111, 99)


def font(size: int):
    for name in (
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    ):
        if pathlib.Path(name).exists():
            return ImageFont.truetype(name, size)
    return ImageFont.load_default()


def glyph(draw: ImageDraw.ImageDraw, box: int, size: int, color) -> None:
    text = "SL"
    f = font(size)
    left, top, right, bottom = draw.textbbox((0, 0), text, font=f)
    w, h = right - left, bottom - top
    draw.text(
        ((box - w) / 2 - left, (box - h) / 2 - top),
        text,
        font=f,
        fill=color,
    )


def any_icon(box: int, path: pathlib.Path) -> None:
    image = Image.new("RGB", (box, box), PAPER)
    draw = ImageDraw.Draw(image)
    inset = max(2, box // 16)
    draw.rectangle(
        [inset, inset, box - inset - 1, box - inset - 1],
        outline=INK,
        width=max(1, box // 64),
    )
    draw.rectangle(
        [inset, inset, inset + max(2, box // 24), box - inset - 1],
        fill=TEAL,
    )
    glyph(draw, box, int(box * 0.42), INK)
    image.save(path)


def maskable_icon(box: int, path: pathlib.Path) -> None:
    image = Image.new("RGB", (box, box), INK)
    draw = ImageDraw.Draw(image)
    safe = box * 0.2
    edge = box - safe
    draw.rectangle([safe, safe, edge, edge], outline=PAPER, width=max(2, box // 96))
    glyph(draw, box, int(box * 0.34), PAPER)
    image.save(path)


def main() -> None:
    any_icon(192, OUT / "icon-192.png")
    any_icon(512, OUT / "icon-512.png")
    maskable_icon(512, OUT / "icon-maskable-512.png")
    for name in ("icon-192.png", "icon-512.png", "icon-maskable-512.png"):
        size = (OUT / name).stat().st_size
        print(f"{name}: {size} bytes")


if __name__ == "__main__":
    main()
