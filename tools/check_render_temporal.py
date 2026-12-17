"""Exercise turntable history and camera cuts. Requires Pillow and a ray tracing GPU."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageChops


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("mesh", type=Path, nargs="?")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as home:
        def record(frames, temporal):
            dest = Path(home) / f"frames-{frames}-{temporal}"
            cmd = [args.exe.resolve(), "--test-keep-pointer", "--view", "-29,16", "--size", "512x512",
                   "--record-loop", dest, "--loop-size", "448x448", "--loop-frames", str(frames),
                   "--render-path", "--render-samples", "16", "--render-quick-denoise",
                   "--look", "matcap=off,gradient=off,backdrop=0.5,shadows=on,softboxes=on,grain=0,"
                   "finish=metal:gothic_pewter,light=studio,floor,tonemap=soft_hdr"]
            if temporal:
                cmd.append("--loop-temporal")
            if args.mesh:
                cmd.append(args.mesh.resolve())
            proc = subprocess.run(cmd, env=dict(os.environ, SCULPT_SETTINGS_DIR=home), capture_output=True,
                                  creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0), timeout=120)
            log = (proc.stdout + proc.stderr).decode(errors="replace")
            files = sorted(dest.glob("*.png"))
            if proc.returncode or len(files) != frames or "validation error" in log.lower() or "unknown " in log.lower():
                raise RuntimeError(log)
            return files

        for frames in (12, 60):
            plain = record(frames, False)
            temporal = record(frames, True)
            changes = []
            for a, b in zip(plain, temporal):
                with Image.open(a) as x, Image.open(b) as y:
                    diff = ImageChops.difference(x.convert("RGB"), y.convert("RGB"))
                    changes.append(max(peak for _, peak in diff.getextrema()))
            print(frames, "frames, largest channel change", max(changes))
            assert changes[0] == 0, "first frame picked up stale history"
            if frames == 12:
                assert max(changes) == 0, "reused history across 30 degree jumps"
            else:
                assert max(changes) > 0, "no stabilization during a slow orbit"


if __name__ == "__main__":
    main()
