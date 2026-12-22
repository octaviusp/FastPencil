#!/usr/bin/env python3
"""Runs the skills' own example scripts with the real CLI, each on a new file.

check.py proves the commands parse; this proves they work. A block is run when it builds what it
uses, which is when it starts from `edit -`. The skills in WALKS are walks through: their bash
blocks run in order in one folder, as written, with a list of workspaces of their own. Usage: python3 -I scripts/try.py <fastpencil> [folder for the images]
"""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WALKS = [ROOT / f"skills/{name}/SKILL.md" for name in ("fastpencil", "component-reuse")]
BLOCK = re.compile(r"```(?:bash|sh)\n(.*?)```", re.S)


def apart(folder: str) -> dict:
    """What is made here is told to nobody: a viewer that is open would show it in a tab."""
    return {**os.environ, "XDG_CONFIG_HOME": f"{folder}/.config"}


def run(cli: str, script: str, folder: str) -> subprocess.CompletedProcess:
    script = script.replace("/tmp/", f"{folder}/")
    # `open` would put a window in front of whoever is at this Mac: only its file is looked at.
    script = f'set -e\nfastpencil() {{ if [ "$1" = open ]; then test -f "$2"; else "{cli}" "$@"; fi; }}\n{script}'
    return subprocess.run(["bash", "-c", script], cwd=folder, env=apart(folder), capture_output=True, text=True, timeout=60)


def main() -> int:
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    cli = str(Path(sys.argv[1]).resolve())
    ran = failed = 0
    keep = Path(sys.argv[2]) if len(sys.argv) == 3 else None

    def told(skill: Path, script: str, folder: str) -> None:
        nonlocal ran, failed
        done = run(cli, script, folder)
        ran += 1
        if done.returncode:
            failed += 1
            print(f"FAIL {skill.relative_to(ROOT)}: {done.stderr.strip()}")
        images = sorted(Path(folder).rglob("*.png"))
        print(f"{skill.parent.name:24} {'FAILED' if done.returncode else 'ok':7} {len(images)} images")
        for image in images if keep else []:
            (keep / f"{skill.parent.name}-{image.name}").write_bytes(image.read_bytes())

    for skill in sorted(ROOT.glob("skills/**/*.md")):
        blocks = BLOCK.findall(skill.read_text(encoding="utf-8"))
        if skill in WALKS:
            with tempfile.TemporaryDirectory() as folder:
                told(skill, "\n".join(blocks), folder)
            continue
        for block in blocks:
            named = re.search(r"-f (\S+\.fig) edit - <<", block)
            if not named:
                continue
            with tempfile.TemporaryDirectory() as folder:
                subprocess.run([cli, "new", f"{folder}/{Path(named[1]).name}"], check=True, capture_output=True, env=apart(folder))
                told(skill, re.sub(r"\bfastpencil new .*", "", block), folder)
    print(f"{ran} scripts, {failed} failed")
    return 1 if failed or not ran else 0


if __name__ == "__main__":
    sys.exit(main())
