"""Render a repeatable suite through the actual picture exporter. Requires Pillow."""
import argparse
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import sys
import tempfile

from PIL import Image, ImageChops

from compare_render_detail import rms

SCENES = {
    "clay": "finish=clay:terracotta,light=studio",
    "gold": "finish=metal:antique_gold,light=strip_studio,brushed=0.45",
    "five": "finish=clay:warm_grey,light=studio,five=on",
    "eight": "finish=clay:warm_grey,light=studio,mylights=8",
    "floor": "finish=metal:antique_gold,light=studio,floorreflect=0.85,floorrough=0.48",
    "skin": "translucent=skin,light=studio",
    "wax": "translucent=wax,light=studio",
    "resin": "finish=resin:amber,light=highkey",
    "fog": "finish=metal:gothic_pewter,light=dramatic,fog=0.1",
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--model", type=Path, help="Use a fixed mesh instead of the built-in demo scene")
    parser.add_argument("--size", default="960x640")
    parser.add_argument("--scenes", nargs="+", choices=SCENES, default=list(SCENES))
    parser.add_argument("--samples", type=int, default=128)
    parser.add_argument("--reference", type=int, default=1024)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--look", default="", help="Extra look options for the candidate only")
    parser.add_argument("--reference-look", default="", help="Extra look options for the reference only")
    parser.add_argument("--denoise", choices=["off", "quick", "intel"], default="off")
    parser.add_argument("--adaptive", action="store_true")
    args = parser.parse_args()
    if args.runs < 1 or min(args.samples, args.reference) < 1:
        parser.error("sample and run counts must be positive")
    if args.model and not args.model.is_file():
        parser.error("model file missing")
    if not args.exe.is_file():
        parser.error("renderer executable missing")
    args.out.mkdir(parents=True, exist_ok=False)
    common = [args.exe.resolve(), "--test-keep-pointer", "--size", args.size, "--render-path"]
    common += {"off": ["--render-no-denoise"], "quick": ["--render-quick-denoise"], "intel": []}[args.denoise]
    common += [args.model.resolve()] if args.model else ["--demo-scene"]
    with tempfile.TemporaryDirectory(dir=args.out.resolve()) as settings, (args.out / "timings.txt").open("w") as log:
        env = dict(os.environ, SCULPT_SETTINGS_DIR=settings)
        for name in args.scenes:
            spec = "matcap=off,softboxes=on,shadows=on,gradient=off,backdrop=0.31,floor,grain=0," + SCENES[name]
            times = []
            for i in range(args.runs + 1):
                ref = i == 0
                png = args.out / f"{name}-{'ref' if ref else i}.png"
                extra = args.reference_look if ref else args.look
                look = spec + ("," + extra if extra else "")
                cmd = common + ["--look", look, "--render-picture", png.resolve(),
                                "--render-samples", str(args.reference if ref else args.samples)]
                if not ref and args.adaptive:
                    cmd += ["--render-stop-clean", "--render-sample-map", (args.out / f"{name}-map-{i}.png").resolve()]
                proc = subprocess.run(cmd, capture_output=True, env=env, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
                output = (proc.stdout + proc.stderr).decode(errors="replace")
                print(cmd, output, file=log, flush=True)
                match = re.search(r"render: .*path traced.*?, ([\d.]+) s, in ", output)
                if proc.returncode or not match or not png.is_file() or "unknown " in output.lower():
                    sys.exit(f"{name} failed, see {log.name}\n{output}")
                if not ref:
                    times.append(float(match[1]))
            reference = args.out / f"{name}-ref.png"
            with Image.open(reference) as a, Image.open(png) as b:
                error = rms(ImageChops.difference(a.convert("RGB"), b.convert("RGB")))
            summary = f"{name}: {median(times):.3f} s median, RGB RMS {error:.3f}"
            print(summary, flush=True)
            print(summary, file=log, flush=True)
            details = subprocess.run(
                [sys.executable, str(Path(__file__).with_name("compare_render_detail.py")), reference, png],
                check=True, capture_output=True, text=True,
            ).stdout
            print(details, end="", flush=True)
            print(details, file=log, flush=True)


if __name__ == "__main__":
    main()
