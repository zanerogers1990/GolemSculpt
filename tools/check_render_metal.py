"""Check the light escaping a row of polished metal fins. Requires Pillow and a ray tracing GPU."""

import argparse
import os
from pathlib import Path
import struct
import subprocess
import tempfile

from PIL import Image


def write_fins(path):
    # Closed parallel plates. With the camera turned eleven degrees, the
    # gaps on the right need more reflections to reach the sky than the left.
    triangles = []
    for j in range(-19, 20):
        vertices = [(j * .051 + .009 * (i & 1), .75 * ((i & 2) - 1), .55 * ((i & 4) - 2))
                    for i in range(8)]
        for a, b, c, d in [(0, 2, 3, 1), (4, 5, 7, 6), (0, 1, 5, 4),
                           (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)]:
            for indices in [(a, b, c), (a, c, d)]:
                xyz = [x for i in indices for x in vertices[i]]
                triangles.append(struct.pack("<12fH", 0, 0, 0, *xyz, 0))
    path.write_bytes(bytes(80) + struct.pack("<I", len(triangles)) + b"".join(triangles))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as home:
        model = Path(home) / "fins.stl"
        write_fins(model)
        path = Path(home) / "fins.png"
        look = ("matcap=off,gradient=off,backdrop=0.095,shadows=on,softboxes=on,grain=0,"
                "finish=none,metallic=1,smoothness=1,flat,light=studio,mylights=0,exposure=5")
        cmd = [args.exe.resolve(), "--test-keep-pointer", "--view", "11,0", "--size", "640x640",
               "--look", look, "--render-picture", path, "--render-path", "--render-no-denoise",
               "--render-samples", "1024", model]
        proc = subprocess.run(cmd, env=dict(os.environ, SCULPT_SETTINGS_DIR=home), capture_output=True,
                              creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0), timeout=120)
        log = (proc.stdout + proc.stderr).decode(errors="replace")
        if proc.returncode or "path traced" not in log or "validation error" in log.lower() or "unknown " in log.lower():
            raise RuntimeError(log)
        with Image.open(path) as picture:
            assert picture.size == (640, 640)
            grey = picture.convert("L")
        # The fin fronts are bright in both versions. Measure the sky
        # reflected down the slots, excluding those fronts. Farther right
        # the remaining light gets fainter but should not abruptly go black.
        gaps = grey.crop((345, 200, 380, 300)).histogram()[:95]
        dark = grey.crop((380, 200, 415, 300)).histogram()
        assert 2000 < sum(gaps) < 2800, "unexpected coverage of plate fronts"
        brightness = sum(i * count for i, count in enumerate(gaps)) / sum(gaps)
        black = sum(dark[:2])
        print(f"Mean gap brightness {brightness:.2f}, near-black pixels farther right {black}")
        assert 35 < brightness < 50, "lost or over-bright metal reflections"
        assert black < 550, "too many dark gaps between facing metal plates"


if __name__ == "__main__":
    main()
