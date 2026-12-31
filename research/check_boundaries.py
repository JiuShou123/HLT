"""Reproduce Static compiler boundary checks with a local CLI. Python 3.10+."""

import argparse
from collections import Counter
from pathlib import Path
import random
import subprocess
import tempfile


def check(cli, path, *flags):
    result = subprocess.run([cli, "check", path, *flags], capture_output=True, timeout=20)
    if result.returncode not in (0, 1, 3) or b"panicked" in result.stderr:
        raise AssertionError(result)
    return result.returncode, result.stdout + result.stderr


def boundaries(cli, folder):
    def expect(path, code, message):
        actual, text = check(cli, path)
        if actual != code or message not in text:
            raise AssertionError((path, actual, text[:200]))

    main = folder / "main.hlt"
    main.write_text("USE(f)\nstart=f()", encoding="utf-8")
    with (folder / "f.hlt").open("wb") as f:
        f.truncate(34 << 20)
    expect(main, 1, b"byte limit")

    for i in range(25):
        child = f"p{i+1}"
        (folder / f"p{i}.hlt").write_text(
            f"USE({child})\nstart=FORK({child}(),{child}())", encoding="utf-8")
    (folder / "p25.hlt").write_text("A=0\nstart=INC(A,HALT)", encoding="utf-8")
    expect(folder / "p0.hlt", 1, b"instance limit")
    expect(folder / "p12.hlt", 0, b"nodes=8192 ")

    for depth in (32, 33):
        main.write_text("start=" + "FORK(" * depth + "HALT" + ")" * depth, encoding="utf-8")
        expect(main, int(depth > 32), b"nesting" if depth > 32 else b"Halted")
    chain = "".join(f"A{i}=A{i+1}\n" for i in range(50000))
    main.write_text("@()\nA=0\nstart=INC(A,HALT)\n" + chain + "A50000=A\n", encoding="utf-8")
    expect(main, 0, b"nodes=1 ")
    arms = ",".join(["p"] * 65536)
    main.write_text(f"@()\nA=0\nstart=FORK({arms})\np=INC(A,HALT)\n", encoding="utf-8")
    expect(main, 0, b"Ready")
    print("Boundary checks passed")


def mutations(cli, folder, count):
    rng = random.Random(20261231)
    (folder / "f.hlt").write_text("@(X,k)\nA=0\nstart=INC(A,INC(X,k))\n", encoding="utf-8")
    main = folder / "test.hlt"
    tokens = ["", "\n", "0", " ,", "//", "*", "(", "@", "\x00", "\ufeff", "🔥", "\r\n",
              "start=", "=", ")", "NEXT", "INC", "B", "\t", "#", "?", "中"]
    stats = Counter()
    for case in range(count):
        static = case % 2
        right = "f(A,NEXT)" if static else "DEC(计,NEXT)"
        src = ("A,计=1,0\nB=A\nstart = FORK(\n DEC(B, NEXT, INC(计, HALT)),\n left, right)"
               f"\nleft=INC(B,HALT)\nright={right}\nHALT")
        for _ in range(rng.randint(1, 6)):
            i = rng.randrange(len(src))
            src = src[:i] + rng.choice(tokens) + src[i + rng.randrange(5):]
        main.write_text(("USE(f)\n" if static else "") + src, encoding="utf-8")
        code, text = check(cli, main)
        stats[code] += 1
        if static and code != 1:
            flat = subprocess.check_output([cli, "expand", main], timeout=10)
            main.write_bytes(flat)
            after, summary = check(cli, main, "--core")
            if after != code or summary.split(b"entry=")[0] != text.split(b"entry=")[0]:
                raise AssertionError((case, src, text, summary))
    print("Mutation exit codes", dict(stats))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--mutations", type=int, default=2000)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        boundaries(args.binary.resolve(), Path(tmp))
        mutations(args.binary.resolve(), Path(tmp), args.mutations)
