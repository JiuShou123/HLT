"""HLT CLI benchmarks. See research/performance.md for methodology."""
import argparse
import hashlib
import json
import os
import platform
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

LINUX = sys.platform.startswith("linux")
ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target" / "release" / ("hlt.exe" if os.name == "nt" else "hlt")


def generate(case, source, expected):
    """Write a program and its complete expected stdout, outside the timed run."""
    kind, size = case.split("-")
    size = int(size)
    flags = ["--seed", "42"]
    status, ticks, steps, value = "halted", 1, 1, "0"
    if kind == "nodes":
        expected.write("halted · ticks=1 steps=1\n")
        for i in range(size):
            source.write(f"A{i}=0\n")
            expected.write(f"A{i} = {int(i == size - 1)}\n")
        source.write(f"start=INC(A{size - 1},HALT)\n")
        return flags, 0
    if kind == "digits":
        source.write("A=" + "9" * size + "\nstart=INC(A,HALT)\n")
        value = "1" + "0" * size
    elif kind == "serial":
        source.write("A=0\nstart=INC(A,start)\n")
        ticks = steps = size
        status, value = "tick limit", str(size)
        flags += ["--ticks", str(ticks)]
    else:
        # The suffix is the number of doublings. All leaves share one counter.
        width = 1 << size
        flags += ["--flows", str(width)]
        op, initial = "INC(A,HALT)", 0
        steps = width
        if kind == "race":
            op, initial = "DEC(A,HALT,HALT)", width // 2
        elif kind == "repeat":
            op, ticks, status = "INC(A,p0)", 10, "tick limit"
            flags += ["--ticks", str(ticks)]
            steps = ticks * width
            value = str(steps)
        elif kind == "chain":
            # All concurrent flows share a long path with one live branch.
            source.write("q0=INC(A,HALT)\n")
            for i in range(4096):
                source.write(f"q{i+1}=FORK(q{i},HALT)\n")
            op = "q4096"
            value = str(width)
        elif kind == "inc":
            value = str(width)
        elif kind in ("memory", "capacity", "budget"):
            status = "host allocation failure"
            ticks = steps = 0
            if kind == "budget":
                flags += ["--steps", str(width - 1)]
                status = "step limit"
        else:
            raise ValueError(case)
        source.write(f"A={initial}\nstart=p{size}\np0={op}\n")
        for i in range(size):
            source.write(f"p{i+1}=FORK(p{i},p{i})\n")
    expected.write(f"{status} · ticks={ticks} steps={steps}\nA = {value}\n")
    return flags, 0 if status == "halted" else 2


def limit_address_space():
    import resource
    resource.setrlimit(resource.RLIMIT_AS, (48 << 20, 48 << 20))


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def measure(case, binary, runs, tmp):
    src, expected, actual, rss = (tmp / f for f in ("case.hlt", "expected", "out", "rss"))
    with src.open("w", encoding="utf-8", newline="\n") as inp, expected.open(
        "w", encoding="utf-8", newline="\n"
    ) as out:
        flags, code = generate(case, inp, out)
    fingerprint = digest(expected)
    limited = case in ("memory-24", "budget-24")
    command = [str(binary), "run", str(src), *flags]
    if LINUX:
        command = ["/usr/bin/time", "-q", "-f", "%M", "-o", str(rss), *command]
    samples, peaks = [], []
    for _ in range(runs):
        with actual.open("wb") as out:
            start = time.perf_counter_ns()
            result = subprocess.run(
                command, stdout=out, stderr=subprocess.PIPE,
                preexec_fn=limit_address_space if limited else None,
            )
            samples.append(round((time.perf_counter_ns() - start) / 1e6, 3))
        matches = digest(actual) == fingerprint
        if result.returncode != code or result.stderr or not matches:
            with actual.open("rb") as stream:
                preview = stream.read(180)
            raise RuntimeError(f"{case}: expected exit {code}, got {result.returncode}, "
                               f"stdout_match={matches}, stdout={preview!r}, stderr={result.stderr[:300]!r}")
        if LINUX:
            peaks.append(int(rss.read_text().strip()))
    peak = f"{max(peaks) / 1024:.2f} MiB" if peaks else "RSS unavailable"
    print(f"{case:18} {statistics.median(samples):9.3f} ms  {peak}", flush=True)
    return dict(case=case, flags=flags, exit_code=code, elapsed_ms=samples,
                peak_rss_kib=peaks, address_limit_mib=48 if limited else None,
                source_sha256=digest(src), stdout_sha256=fingerprint)


def main():
    cases = ["inc-16", "race-16", "inc-20", "race-20", "inc-22", "race-22",
             "chain-16", "repeat-20", "serial-1000000", "nodes-100000", "nodes-1000000",
             "digits-10000", "budget-24", "memory-24", "capacity-60"]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=BINARY)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--case", choices=cases, action="append", help="repeatable")
    parser.add_argument("--json", type=Path, help="write raw samples to a new file")
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    if args.json and args.json.exists():
        parser.error("choose a new JSON filename")
    if LINUX and not Path("/usr/bin/time").is_file():
        parser.error("install GNU time at /usr/bin/time")
    binary = args.binary.resolve()
    version = subprocess.check_output([str(binary), "--version"], text=True).strip()
    data = dict(version=version, binary_sha256=digest(binary), os=platform.system(),
                kernel=platform.release(), machine=platform.machine(),
                python=platform.python_version(), results=[], skipped=[])
    if LINUX:
        for filename, field, key in [("cpuinfo", "model name", "cpu"),
                                     ("meminfo", "MemTotal", "memory")]:
            for line in Path("/proc", filename).read_text().splitlines():
                if line.startswith(field):
                    data[key] = line.split(":", 1)[1].strip()
                    break
    print(version, "· median elapsed time / maximum peak RSS")
    with tempfile.TemporaryDirectory() as directory:
        for case in args.case or cases:
            if (case in ("memory-24", "budget-24") and not LINUX) or (
                case == "capacity-60" and sys.maxsize < 2**63 - 1
            ):
                print("SKIP", case)
                data["skipped"].append(case)
                continue
            data["results"].append(measure(case, binary, args.runs, Path(directory)))
    if args.json:
        with args.json.open("x", encoding="utf-8") as file:
            json.dump(data, file, indent=2, ensure_ascii=False)
            file.write("\n")


if __name__ == "__main__":
    main()
