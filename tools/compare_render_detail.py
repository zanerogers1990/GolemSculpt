"""Compare registered render PNGs with a high-sample reference (requires Pillow)."""

import argparse
import math
from pathlib import Path

from PIL import Image, ImageChops, ImageFilter


def rms(image, mask=None):
    histogram = image.histogram(mask)
    count = sum(histogram)
    if not count:
        return math.nan
    return math.sqrt(sum((i % 256) ** 2 * n for i, n in enumerate(histogram)) / count)


def read(path):
    with Image.open(path) as picture:
        return picture.convert("RGBA")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("renders", type=Path, nargs="+")
    args = parser.parse_args()
    reference = read(args.reference)
    # Use the same edge pixels for every candidate. A blurred render must
    # not get an easier comparison by losing its fine edges.
    gray = reference.convert("L")
    span = ImageChops.subtract(gray.filter(ImageFilter.MaxFilter(3)), gray.filter(ImageFilter.MinFilter(3)))
    edges = span.point(lambda value: 255 if value >= 32 else 0)
    print(f"{reference.width} x {reference.height}, {edges.histogram()[255]} high-contrast pixels")
    print("RGB RMS   edge RMS   worst 16x16   alpha RMS   render")
    for path in args.renders:
        candidate = read(path)
        if candidate.size != reference.size:
            parser.error(f"{path} differs in size from {args.reference}")
        # Compare unassociated colour and coverage separately.
        delta = ImageChops.difference(reference, candidate)
        rgb = delta.convert("RGB")
        worst = max(
            rms(rgb.crop((x, y, min(x + 16, rgb.width), min(y + 16, rgb.height))))
            for y in range(0, rgb.height, 16)
            for x in range(0, rgb.width, 16)
        )
        alpha = rms(delta.getchannel("A"))
        print(f"{rms(rgb):7.3f}   {rms(rgb, edges):8.3f}   {worst:11.3f}   {alpha:9.3f}   {path}")


if __name__ == "__main__":
    main()
