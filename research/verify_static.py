"""Differential checks for HLT Static. Standard library only, Python 3.10+.

Generate a structured project first. One path prints .hlt, the other interprets
the structure directly using lexical frames. No Rust parser, generated names,
binary FORK tree or exported program is used by the reference interpreter.
"""

import argparse
from collections import Counter, defaultdict, deque
from dataclasses import dataclass
from pathlib import Path
import random
import re
import subprocess
import tempfile

TICKS, STEPS, FLOWS = 7, 48, 32
MASK = (1 << 64) - 1


def words(seed):
    while True:
        seed = (seed + 0x9E3779B97F4A7C15) & MASK
        z = ((seed ^ (seed >> 30)) * 0xBF58476D1CE4E5B9) & MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
        yield z ^ (z >> 31)


def winners(indices, available, stream):
    if available >= len(indices):
        return indices
    # Maintain the unsampled suffix as a separate list.
    pool = indices.copy()
    chosen = []
    for _ in range(available):
        size = len(pool)
        x = next(stream)
        while x < (1 << 64) % size:
            x = next(stream)
        j = x % size
        chosen.append(pool[j])
        pool[j] = pool[0]
        pool.pop(0)
    return chosen


@dataclass
class Module:
    imports: tuple
    params: tuple
    nodes: dict
    aliases: dict
    ops: dict


def expression(expr, separator=", "):
    if isinstance(expr, str):
        return expr
    op, *args = expr
    return op + "(" + separator.join(expression(arg) for arg in args) + ")"


def render(module, legacy):
    lines = [f"USE(./{name})" for name in module.imports]
    if module.params:
        lines.append("@(" + ", ".join(module.params) + ")")
    if legacy:
        lines.extend(f"{name}={value}" for name, value in module.nodes.items())
    elif module.nodes:
        lines.append(", ".join(module.nodes) + " = " +
                     ", ".join(map(str, module.nodes.values())))
    for name, body in module.ops.items():
        if legacy:
            lines.append(f"{name} = {expression(body)}")
        else:
            lines.append(f"{name} =\n    " + expression(body, ", # arg\n        "))
            if name == "start":
                lines.extend(f"{a}={b}" for a, b in module.aliases.items())
    return "\n".join(lines) + "\n"


def generate(rng, legacy):
    """Targets include backward edges, pure FORK cycles and duplicated branches."""
    nodes = {"甲": rng.randrange(4), "B": rng.randrange(4), "T": rng.randrange(3)}
    labels = ["start", "p", "q", "r", "s"]
    aliases = {} if legacy else {"C": "D", "D": "甲"}
    counters = list(nodes) + list(aliases)
    ops = {}
    for i, label in enumerate(labels):
        targets = labels + ["HALT"] * 4 + (["NEXT"] * 3 if i < 4 else [])
        a, b = rng.choices(targets, k=2)
        x = rng.choice(counters)
        candidates = [
            ("INC", x, a), ("DEC", x, a, b), ("DEC", x, a),
            ("FORK", a, b), ("FORK", a, a), ("FORK", ("INC", x, a), b),
            ("DEC", x, ("INC", rng.choice(counters), a), b),
        ]
        if not legacy:
            candidates += [
                ("FORK",), ("FORK", a), ("FORK", a, b, a, b),
                ("leaf", x, a, b), ("wrap", x, a),
                ("twice", ("leaf", x, a, b)),
                ("DEC", x, ("wrap", x, a)),
            ]
        ops[label] = rng.choice(candidates)
    if legacy:
        return {"main": Module((), (), nodes, aliases, ops)}

    # Multiple draws at separate nodes exercise the order of RNG consumption.
    def race(node):
        return ("FORK", ("leaf", node, "p", "q"), ("leaf", node, "r", "s"))

    ops["start"] = rng.choice([
        ("FORK", race("C"), race("B"), ("wrap", "T", "NEXT")),
        ("twice", ("wrap", "C", ("wrap", "B", "NEXT"))),
        ("FORK", ("wrap", "B", "NEXT"), ("wrap", "B", "p"), "p", "p"),
        ("FORK", ("leaf", "甲", "NEXT", "q"), "r"),
        ("wrap", "C", ("INC", "D", "NEXT")),
        ops["start"],
    ])
    leaf = Module((), ("X", "yes", "no"), {"T": rng.randrange(3)}, {"Y": "X"}, {
        "start": ("DEC", "Y", "NEXT", "no"),
        "save": ("INC", "T", "yes"),
    })
    wrap = Module(("leaf",), ("X", "k"), {"T": rng.randrange(2)}, {"Y": "X"}, {
        "start": ("leaf", "Y", "NEXT", ("INC", "T", "k")),
        "after": ("DEC", "T", "k"),
    })
    twice = Module((), ("k",), {}, {}, {"start": ("FORK", "k", "k")})
    return {
        "main": Module(("leaf", "wrap", "twice"), (), nodes, aliases, ops),
        "leaf": leaf, "wrap": wrap, "twice": twice,
    }


class Frame:
    def __init__(self, module, args):
        self.module = module
        self.env = dict(zip(module.params, args, strict=True))
        self.ops = {}

    def bind(self, expr, following, frames, project):
        if isinstance(expr, str):
            if expr == "HALT":
                return ("HALT",)
            if expr == "NEXT":
                return ("ref", self, following)
            if expr in self.env:
                return self.env[expr]
            return ("ref", self, expr)
        op, *args = expr
        bound = [self.bind(arg, following, frames, project) for arg in args]
        if op in project:
            child = Frame(project[op], bound)
            frames.append(child)
            return ("ref", child, "start")
        return (op, *bound)


def instantiate(project):
    root = Frame(project["main"], [])
    frames = deque([root])
    values = []
    while frames:
        current = frames.popleft()
        module = current.module
        for name, initial in module.nodes.items():
            current.env[name] = len(values)
            values.append(initial)
        for name, target in module.aliases.items():
            while target in module.aliases:
                target = module.aliases[target]
            current.env[name] = current.env[target]
        labels = [*module.ops, None]
        for label, following in zip(labels, labels[1:]):
            current.ops[label] = current.bind(module.ops[label], following, frames, project)
    return values, [("ref", root, "start")]


class Divergence(Exception):
    pass


def expand(expr, path=frozenset()):
    kind, *args = expr
    if kind == "ref":
        if expr in path:
            raise Divergence
        frame, name = args
        yield from expand(frame.ops[name], path | {expr})
    elif kind == "FORK":
        for branch in args:
            yield from expand(branch, path)
    elif kind != "HALT":
        yield expr


def reference(project, seed):
    values, frontier = instantiate(project)
    stream = words(seed)
    trace = []
    for tick in range(TICKS + 1):
        try:
            requests = [req for branch in frontier for req in expand(branch)]
        except Divergence:
            yield tick, "divergent", values.copy(), trace.copy()
            return
        reason = None
        if not requests:
            reason = "halted"
        elif tick == TICKS:
            reason = "tick limit"
        elif len(requests) > FLOWS:
            reason = "flow limit"
        elif len(requests) + len(trace) > STEPS:
            reason = "step limit"
        if reason is not None:
            yield tick, reason, values.copy(), trace.copy()
            return
        # Probe each committed prefix by stopping the CLI before its next tick.
        yield tick, "tick limit", values.copy(), trace.copy()
        dec = defaultdict(list)
        inc = Counter()
        frontier = []
        for index, (op, node, *targets) in enumerate(requests):
            trace.append((tick + 1, op, node))
            frontier.append(targets[-1])
            if op == "DEC":
                dec[node].append(index)
            else:
                inc[node] += 1
        for node, value in enumerate(values):
            for w in winners(dec[node], value, stream):
                frontier[w] = requests[w][2]
            values[node] = max(0, value - len(dec[node])) + inc[node]


def invoke(binary, *args):
    p = subprocess.run([binary, *args], capture_output=True, timeout=10)
    if p.returncode not in (0, 2, 3) or p.stderr:
        raise RuntimeError((args, p.returncode, p.stderr[:500]))
    return p.returncode, p.stdout.decode("utf-8").splitlines()


def verify(binary, path, seed, expected, *, core=False):
    ticks, outcome, values, trace = expected
    limit = ticks if outcome == "tick limit" else TICKS
    flags = ["--seed", str(seed), "--ticks", str(limit), "--trace",
             "--steps", str(STEPS), "--flows", str(FLOWS)]
    if core:
        flags.append("--core")
    code, lines = invoke(binary, "run", path, *flags)
    actual = []
    for line in lines:
        if not line.startswith("tick="):
            break
        m = re.fullmatch(r"tick=(\d+) line=.+ (Inc|Dec)\((\d+), .+\)", line)
        actual.append((int(m[1]), m[2].upper(), int(m[3])))
    state = lines[len(actual)]
    counters = [int(s.rsplit(" = ", 1)[1]) for s in lines[len(actual)+1:]]
    reason = state.split(" · ")[0]
    if reason.startswith("zero-time divergence"):
        reason = "divergent"
    if (code != {"divergent": 3, "halted": 0}.get(outcome, 2)
            or reason != outcome or counters != values or actual != trace
            or not state.endswith(f" · ticks={ticks} steps={len(trace)}")):
        raise AssertionError((expected, code, lines))
    return code, lines, flags


def suite(binary, directory, count, seed, previous=None):
    stats = Counter()
    probes = 0
    legacy = previous is not None
    main = directory / "main.hlt"
    flat = directory / "standalone" / "flat.hlt"
    flat.parent.mkdir(exist_ok=True)
    for case in range(count):
        rng = random.Random(seed + case)
        run_seed = rng.getrandbits(64)
        project = generate(rng, legacy)
        files = {name: render(mod, legacy) for name, mod in project.items()}
        try:
            for name, source in files.items():
                (directory / f"{name}.hlt").write_text(source, encoding="utf-8")
            for expected in reference(project, run_seed):
                code, lines, flags = verify(binary, main, run_seed, expected)
                probes += 1
            if legacy:
                if (code, lines) != invoke(previous, "run", main, *flags):
                    raise AssertionError("0.1.3 trace or output differs")
            else:
                flat.unlink(missing_ok=True)
                invoke(binary, "expand", main, "-o", flat)
                verify(binary, flat, run_seed, expected, core=True)
            stats[expected[1]] += 1
        except Exception as e:
            raise RuntimeError(f"case seed {seed + case}, run seed {run_seed}, {files}") from e
    print("Core" if legacy else "Static", count, "cases,", probes, "prefixes,", dict(stats),
          flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--previous", type=Path, help="optional 0.1.3 CLI for compatibility")
    parser.add_argument("--cases", type=int, default=100, help="per suite")
    parser.add_argument("--seed", type=int, default=20261231)
    args = parser.parse_args()
    if args.cases < 1:
        parser.error("expected a positive number of cases")
    with tempfile.TemporaryDirectory() as folder:
        suite(args.binary.resolve(), Path(folder), args.cases, args.seed)
        if args.previous:
            suite(args.binary.resolve(), Path(folder), args.cases, args.seed,
                  args.previous.resolve())


if __name__ == "__main__":
    main()
