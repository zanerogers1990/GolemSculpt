"""Check sculpt spotlight falloff and fog in exported pictures. Requires Pillow and ray tracing."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageChops, ImageStat


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as home:
        def render(name, spec, preview=False):
            picture = Path(home) / (name + ".png")
            look = ("matcap=off,gradient=off,backdrop=0.1,light=cinematic,mylights=1,"
                    "spotlight,spotdistance=1.5,coneangle=32,feather=0.4,grain=0," + spec)
            cmd = [args.exe.resolve(), "--test-keep-pointer", "--size", "768x512",
                   "--look", look, "--render-picture", picture, "--render-samples", "128"]
            if not preview:
                cmd += ["--render-path", "--render-no-denoise"]
            proc = subprocess.run(cmd, env=dict(os.environ, SCULPT_SETTINGS_DIR=home),
                                  capture_output=True, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            log = (proc.stdout + proc.stderr).decode(errors="replace")
            if (proc.returncode or (not preview and "path traced" not in log)
                    or "unknown " in log.lower() or "validation error" in log.lower()):
                raise RuntimeError(f"{name} failed\n{log}")
            with Image.open(picture) as im:
                return im.convert("RGB")

        narrow = render("tight", "coneangle=14,beam=0")
        assert narrow.tobytes() == render("dry", "coneangle=14,beam=8").tobytes()
        wide = render("wide", "coneangle=90")
        assert ImageStat.Stat(wide).mean[0] > ImageStat.Stat(narrow).mean[0] + 1
        hard = render("hard", "feather=0")
        soft = render("soft", "feather=0.9")
        assert ImageStat.Stat(hard).mean[0] > ImageStat.Stat(soft).mean[0]
        for preview in [True, False]:
            fog = "fog=0.2,fogtoward=0.2,beam="
            dim = render("dim", fog + "0", preview)
            bright = render("bright", fog + "5", preview)
            # The left margin is outside the model. Only the air can light it.
            gain = ImageChops.subtract(bright, dim).crop((0, 0, 230, 512))
            assert sum(gain.getchannel("R").histogram()[6:]) > 100, "missing beam in the air"
        print("Spotlight checks passed")


if __name__ == "__main__":
    main()
