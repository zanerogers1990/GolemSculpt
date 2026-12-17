"""Check highlight compression on a path-traced sphere. Requires Pillow and a ray tracing GPU."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageChops, ImageStat


def peak(image):
    r, g, b = image.convert("RGB").split()
    return ImageChops.lighter(ImageChops.lighter(r, g), b)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as home:
        def render(curve, exposure, transparent=False, background=0.1):
            path = Path(home) / f"{curve}-{exposure}-{transparent}.png"
            look = (f"matcap=off,gradient=off,backdrop={background},shadows=on,softboxes=on,grain=0,"
                    "finish=none,metallic=1,smoothness=0.84,light=strip_studio,bloom=off,vignette=off,"
                    f"tonemap={curve},exposure={exposure}")
            cmd = [args.exe.resolve(), "--test-keep-pointer", "--view", "-29,16", "--size", "640x640",
                   "--look", look, "--render-picture", path, "--render-path", "--render-no-denoise",
                   "--render-samples", "128"]
            if transparent:
                cmd.append("--render-transparent")
            proc = subprocess.run(cmd, env=dict(os.environ, SCULPT_SETTINGS_DIR=home), capture_output=True,
                                  creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0), timeout=120)
            log = (proc.stdout + proc.stderr).decode(errors="replace")
            if proc.returncode or "path traced" not in log or "validation error" in log.lower() or "unknown " in log.lower():
                raise RuntimeError(log)
            with Image.open(path) as im:
                assert im.size == (640, 640)
                return im.convert("RGBA")

        pbr = render("pbr", 2)
        soft = render("soft_hdr", 2)
        before, after = peak(pbr), peak(soft)
        print("peak >= 250", sum(before.histogram()[250:]), sum(after.histogram()[250:]))
        print("peak 255", before.histogram()[255], after.histogram()[255])
        a, b = [render(curve, 2, True).getchannel("A") for curve in ["pbr", "soft_hdr"]]
        assert a.getextrema() == (0, 255) and a.tobytes() == b.tobytes(), "coverage changed"
        # At the silhouette a bright reflection can contribute to an otherwise
        # dim pixel. Check midtones only on the fully covered part of the sphere.
        mid = ImageChops.darker(before.point(lambda v: 255 if v < 190 else 0),
                               a.point(lambda v: 255 if v == 255 else 0))
        assert mid.histogram()[255] > 1000
        diff = ImageChops.difference(pbr.convert("RGB"), soft.convert("RGB"))
        assert max(hi for lo, hi in ImageStat.Stat(diff, mid).extrema) <= 1, "midtones shifted"
        assert before.histogram()[255] > 500
        assert after.histogram()[255] < before.histogram()[255] * 0.05, "clipped highlight"
        assert sum(after.histogram()[250:]) < sum(before.histogram()[250:]) * 0.6
        assert pbr.getpixel((10, 10)) == soft.getpixel((10, 10)), "picked background shifted"
        white = render("soft_hdr", -2, background=1.0)
        assert white.getpixel((10, 10))[:3] == (255, 255, 255), "white backdrop darkened"


if __name__ == "__main__":
    main()
