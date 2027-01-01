"""Compare D1 against the independent Python model and Static on finite projects."""
import argparse
from collections import deque
from pathlib import Path
import random
import tempfile

from verify_static import generate, invoke, reference, render, TICKS, FLOWS, STEPS


def layout(project):
    # Static's node order is breadth-first. Nested argument sites belong to
    # their lexical parent and are numbered before the enclosing call.
    queue = deque([("main", ())])
    names = []
    initial = []

    def sites(expr):
        if isinstance(expr, tuple):
            for arg in expr[1:]:
                yield from sites(arg)
            if expr[0] in project:
                yield expr[0]

    while queue:
        name, path = queue.popleft()
        mod = project[name]
        prefix = "[" + ".".join(map(str, path)) + "]." if path else ""
        names.extend(prefix + n for n in mod.nodes)
        initial.extend(mod.nodes.values())
        children = [f for op in mod.ops.values() for f in sites(op)]
        queue.extend((f, (*path, j)) for j, f in enumerate(children))
    return names, initial


def verify(binary, main, project, seed):
    flags = ["--each-tick", "--ticks", str(TICKS), "--steps", str(STEPS),
             "--flows", str(FLOWS), "--seed", str(seed)]
    static, flat = invoke(binary, "run", main, *flags)
    code, rows = invoke(binary, "run", main, "--dynamic", "--private", *flags)
    names, initial = layout(project)
    expected = list(reference(project, seed))
    if len(flat) != len(rows) or len(rows) != len(expected) + 1 or static != code:
        raise AssertionError((flat, rows))
    for a, b, (tick, reason, values, trace) in zip(flat[:-1], rows[:-1], expected, strict=True):
        fields = b.split()
        # Compare the exact ordered rows, including unchanged roots. Rebuilding
        # a dict would hide duplicate names, missing values and unknown paths.
        visible = [f"{name}={value}" for name, default, value in zip(names, initial, values, strict=True)
                   if not name.startswith("[") or default != value]
        regular = [int(f.rsplit("=", 1)[1]) for f in a.split()[1:]]
        if fields[0] != f"tick={tick}" or regular != values or fields[1:] != visible:
            raise AssertionError((a, b, tick, values, names))
    dirty = sum(x != y for x, y in zip(initial, values, strict=True))
    if not rows[-1].endswith(f" dirty={dirty}"):
        raise AssertionError((rows[-1], dirty))
    for output in [flat[-1], rows[-1]]:
        actual = output.split(" · ")[0]
        if actual.startswith("zero-time divergence"):
            actual = "divergent"
        if actual != reason or f"ticks={tick} steps={len(trace)}" != output.split(" · ")[1].split(" dirty=")[0]:
            raise AssertionError((output, expected[-1]))
    return len(expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--cases", type=int, default=100)
    parser.add_argument("--seed", type=int, default=20270101)
    args = parser.parse_args()
    total = 0
    with tempfile.TemporaryDirectory() as tmp:
        for i in range(args.cases):
            rng = random.Random(args.seed + i)
            seed = rng.getrandbits(64)
            project = generate(rng, False)
            for name, mod in project.items():
                (Path(tmp) / f"{name}.hlt").write_text(render(mod, False), encoding="utf-8")
            try:
                total += verify(args.binary.resolve(), Path(tmp) / "main.hlt", project, seed)
            except Exception as exc:
                raise RuntimeError(f"project seed {args.seed + i}, RNG seed {seed}") from exc
    print(f"Dynamic + Static + Python: {args.cases} projects, {total} snapshots matched")


if __name__ == "__main__":
    main()
