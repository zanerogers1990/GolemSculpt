"""Check subpixel silhouettes on a ray tracing GPU with Pillow."""

import argparse
from math import cos, pi, sin
import os
from pathlib import Path
from struct import pack
import subprocess
import tempfile

from PIL import Image, ImageChops, ImageStat


def write_grid(path):
    # Four banks of flat wires with six widths, viewed straight on.
    triangles = []
    for bank, angle in enumerate([0, pi / 2, pi / 4, 0.38]):
        c, s = cos(angle), sin(angle)
        x, y = (bank % 2 - .5) * 1.14, (bank // 2 - .5) * 1.14
        for i in range(49):
            corners = []
            for k in range(8):
                u = .38 * (2 * (k & 1) - 1)
                t = .0163 * (i - 24) + (i % 6 + 1) * .00029 * ((k & 2) - 1)
                corners.append((x + c*u - s*t, -.0003 * ((k & 4) - 2), y + s*u + c*t))
            for a, b, d, e in [(0, 2, 3, 1), (4, 5, 7, 6), (0, 1, 5, 4),
                               (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)]:
                for indices in [(a, b, d), (a, d, e)]:
                    xyz = [r for index in indices for r in corners[index]]
                    triangles.append(pack("<12fH", 0, 0, 0, *xyz, 0))
    path.write_bytes(bytes(80) + pack("<I", len(triangles)) + b"".join(triangles))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as home:
        mesh = Path(home) / "wires.stl"
        write_grid(mesh)

        def render(name, samples, *flags):
            dest = Path(home) / (name + ".png")
            look = ("matcap=off,gradient=off,backdrop=0.095,shadows=on,softboxes=on,grain=0,"
                    "flat,finish=metal:gothic_pewter,light=studio")
            cmd = [args.exe.resolve(), "--test-keep-pointer", "--view", "0,0", "--size", "769x769",
                   "--look", look, "--render-picture", dest, "--render-samples", str(samples),
                   "--render-path", "--render-transparent", *flags, mesh]
            proc = subprocess.run(cmd, env=dict(os.environ, SCULPT_SETTINGS_DIR=home), capture_output=True,
                                  creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0), timeout=120)
            log = (proc.stdout + proc.stderr).decode(errors="replace")
            if proc.returncode or "path traced" not in log or "validation error" in log.lower() or "unknown " in log.lower():
                raise RuntimeError(log)
            with Image.open(dest) as im:
                assert im.size == (769, 769)
                return im.getchannel("A")

        reference = render("reference", 4096, "--render-no-denoise")
        assert sum(reference.histogram()[1:255]) > 20000, "missing wire grid"
        for name, flags in [("fixed", ["--render-no-denoise"]), ("adaptive", ["--render-stop-clean"])]:
            alpha = render(name, 256, *flags)
            error = ImageStat.Stat(ImageChops.difference(alpha, reference)).rms[0]
            print(f"{name} alpha RMS {error:.4f}")
            limit = 0.37 if name == "fixed" else 0.75
            assert error < limit, f"{name} lost thin-wire coverage"


if __name__ == "__main__":
    main()
