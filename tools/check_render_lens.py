"""Check aperture, focus and silhouette coverage. Requires Pillow and a ray tracing GPU."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as folder:
        def render(name, settings, denoise=False):
            path = Path(folder) / f"{name}.png"
            cmd = [args.exe.resolve(), "--test-keep-pointer", "--size", "640x640",
                   "--look", "matcap=off,grain=0,finish=metal:gothic_pewter,light=studio," + settings,
                   "--render-picture", path, "--render-path", "--render-samples", "128",
                   "--render-transparent", "--render-quick-denoise" if denoise else "--render-no-denoise"]
            proc = subprocess.run(cmd, env=dict(os.environ, SCULPT_SETTINGS_DIR=folder), capture_output=True,
                                  creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0), timeout=120)
            log = (proc.stdout + proc.stderr).decode(errors="replace")
            if proc.returncode or "path traced" not in log or "validation error" in log.lower() or "unknown " in log.lower():
                raise RuntimeError(log)
            with Image.open(path) as im:
                assert im.size == (640, 640)
                return im.convert("RGBA")

        pin = render("pin", "dof=off")
        off = render("off", "dof=off,physical_lens,focus_pivot")
        assert pin.tobytes() == off.tobytes(), "lens active with depth of field disabled"
        lens = "dof,physical_lens,focus=0.4,aperture="
        wide = render("wide", lens + "1.4")
        stopped = render("stopped", lens + "16")
        filtered = render("filtered", lens + "1.4", denoise=True)
        assert wide.getchannel("A").tobytes() == filtered.getchannel("A").tobytes(), "denoising changed coverage"

        def partial(im):
            return sum(im.getchannel("A").histogram()[1:255])

        print("Partially covered pixels at f/1.4 and f/16", partial(wide), partial(stopped))
        assert partial(wide) > partial(stopped) > 0, "closing the iris did not reduce defocus"
        pivot = render("pivot", lens + "1.4,focus_pivot")
        assert pivot.tobytes() != wide.tobytes(), "pivot focus did not replace manual focus"


if __name__ == "__main__":
    main()
