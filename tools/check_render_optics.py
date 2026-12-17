"""Smoke-test path traced caustics, surface wear and alpha on a ray tracing GPU. Requires Pillow."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageChops


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("out", type=Path, help="A new directory for comparisons")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(dir=args.out.resolve()) as home:
        def render(name, spec, *flags):
            out = args.out / (name + ".png")
            cmd = [args.exe.resolve(), "--test-keep-pointer", "--size", "768x512",
                   "--look", "matcap=off,gradient=off,grain=0,light=studio,shadows=on,backdrop=0.31," + spec,
                   "--render-picture", out.resolve(), "--render-path", "--render-samples", "128", *flags]
            proc = subprocess.run(cmd, env=dict(os.environ, SCULPT_SETTINGS_DIR=home),
                                  capture_output=True, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
            log = (proc.stdout + proc.stderr).decode(errors="replace")
            (args.out / (name + ".log")).write_text(log, encoding="utf-8")
            if proc.returncode or "path traced" not in log or "unknown " in log.lower():
                raise RuntimeError(f"{name} failed\n{log}")
            with Image.open(out) as picture:
                return picture.convert("RGBA")

        resin = "finish=resin:clear,softboxes=off,rotation=225,softness=0.06"
        floor = resin + ",floor"
        raw = "--render-no-denoise"
        before = render("straight", floor, raw)
        after = render("focused", floor + ",caustics=1", raw)
        # Check for concentrated light on the exposed floor, outside the
        # sphere's silhouette. A change that only darkens shadows must fail.
        region = (0, 365, 768, 512)
        gain = ImageChops.subtract(after.convert("L"), before.convert("L")).crop(region)
        assert sum(gain.histogram()[40:]) > 100, "missing pool of focused light"
        a = render("no-floor", resin + ",floor=off", raw)
        b = render("no-floor-enabled", resin + ",floor=off,caustics=1", raw)
        assert a.tobytes() == b.tobytes(), "caustics changed a picture without a floor"
        combined = render("transparent", floor + ",caustics=1,volumehaze,scratches=0.3",
                          "--render-transparent", "--render-stop-clean", "--render-quick-denoise")
        assert combined.getchannel("A").getextrema() == (0, 255), "coverage disappeared"
        metal = "finish=metal:antique_gold,softboxes,light=strip_studio"
        polished = render("polished", metal, raw)
        for control in ["scratches", "fingerprints", "roughnessvariation"]:
            worn = render(control, metal + f",{control}=1", raw)
            assert worn.tobytes() != polished.tobytes(), f"{control} had no effect"
        paint = (raw, "--demo-paint", "lit")
        a = render("painted", "softboxes", *paint)
        b = render("painted-worn", "softboxes,scratches=1,fingerprints=0.8,roughnessvariation=0.5", *paint)
        assert a.tobytes() != b.tobytes(), "wear did not reach the painted shader"
        print(f"Optics checks passed. Images and logs in {args.out}")


if __name__ == "__main__":
    main()
