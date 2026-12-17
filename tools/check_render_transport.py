"""Check floor lighting in glossy bounces. Requires Pillow and a ray tracing GPU."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageStat


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as home:
        def render(name, look):
            path = Path(home) / (name + ".png")
            spec = ("matcap=off,gradient=off,backdrop=0.68,shadows=on,softboxes=on,"
                    "grain=0,light=studio,floor," + look)
            cmd = [args.exe.resolve(), "--test-keep-pointer", "--view", "-29,16",
                   "--size", "896x896", "--look", spec, "--render-picture", path,
                   "--render-path", "--render-no-denoise", "--render-samples", "256"]
            proc = subprocess.run(cmd, env=dict(os.environ, SCULPT_SETTINGS_DIR=home),
                                  capture_output=True, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            log = (proc.stdout + proc.stderr).decode(errors="replace")
            if (proc.returncode or "path traced" not in log or "unknown " in log.lower()
                    or "validation error" in log.lower()):
                raise RuntimeError(f"{name} failed\n{log}")
            with Image.open(path) as im:
                assert im.size == (896, 896), im.size
                return im.convert("L")

        # Default sphere. Both strips are on the object, above the floor.
        # With the rig off, only occlusion of the sky darkens the reflected
        # floor. With multiple panels the contact still has to read clearly.
        for name, look, minimum in [
            ("sky", "finish=none,metallic=1,smoothness=0.96,mylights=0", 15),
            ("pewter", "finish=metal:gothic_pewter", 5),
            ("strip", "finish=metal:worn_steel,light=strip_studio,exposure=0.35", 4),
        ]:
            picture = render(name, look)
            def strip(y):
                return ImageStat.Stat(picture.crop((414, y, 482, y + 10))).mean[0]
            reflected, contact = strip(566), strip(645)
            print(f"{name}: reflected floor {reflected:.1f}, contact {contact:.1f}")
            assert reflected - contact > minimum, f"{name} lost its reflected contact shadow"


if __name__ == "__main__":
    main()
