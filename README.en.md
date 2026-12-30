# HLT Core

[简体中文](README.md) · English · [Download v0.1.3](https://github.com/JiuShou123/HLT/releases/tag/v0.1.3)

**A synchronous counter machine with randomized arbitration · Research preview**

What happens when two execution flows try to take the last unit from a counter at exactly the same time? HLT Core lets you write the experiment, follow each tick, and replay it with a different seed.

## Try a race

```hlt
A = 1
Left = 0
Right = 0

start = FORK(DEC(A, INC(Left, HALT), HALT), DEC(A, INC(Right, HALT), HALT))
```

Both flows request one unit from A on the first tick. Exactly one succeeds. The winner increments its score on the second tick. The losing flow ends immediately. Both runs take **two ticks and three steps**, even when different flows win.

Extract the archive for your platform and open a terminal in the extracted directory. The bundled [race](examples/race.hlt) uses the names 左 (left) and 右 (right).

**Linux x64**

```sh
./hlt run examples/race.hlt --seed 42
./hlt run examples/race.hlt --seed 2
```

**Windows x64 · PowerShell**

```powershell
.\hlt.exe run examples\race.hlt --seed 42
.\hlt.exe run examples\race.hlt --seed 2
```

In this version, seed 42 gives the point to the right and seed 2 to the left. Add `--trace` to see each committed request. Without a seed, the CLI uses system randomness.

## The model

A program declares a fixed set of **nodes** (natural-number counters, including zero), an initial value for each node, a finite control graph, and an entry named `start`. The state records all node values and the number of **execution flows** at each control position. Two flows at the same position still count twice.

| Operation | Steps | Effect |
|---|---:|---|
| `INC(N, p)` | 1 | Add one to N and continue at p. |
| `DEC(N, yes, no)` | 1 | Try to take one from N. On success continue at yes, otherwise at no. |
| `FORK(p, q)` | 0 | Replace the current flow with two flows at p and q. |
| `HALT` | 0 | End the current flow. The machine halts when no flows remain. |

A **tick** measures elapsed machine time. A **step** counts one INC or DEC request, including a failed DEC. First, the machine expands forks and removes halted flows without advancing time. An infinite expansion causes zero-time divergence. Otherwise, each remaining flow submits one request. All requests use the same snapshot and commit together in one tick.

For a counter starting at `n` with `d` decrements and `i` increments, the new value is `max(0, n - d) + i`. Units added this tick become available on the next tick. The machine selects exactly `min(n, d)` successful decrements. With independent uniform random words, all winner subsets of that size have equal probability. The Rust library accepts custom random sources.

## Writing programs

Each declaration or operation occupies one line. An **alias** names an operation. Here `start` and `move` refer to the same DEC. Pure alias cycles such as `start = start` fail to compile.

```hlt
A = 3
B = 0

start = move
move = DEC(A, NEXT, HALT)
    INC(B, move)
```

- `NEXT` refers to the next operation, skipping blank lines, comments and node declarations. Every NEXT on a line has the same target. A missing target is a compile error. Indentation and line breaks alone never transfer control.
- `DEC(N, p)` abbreviates `DEC(N, p, p)`. It costs one step even when N is zero.
- A nested operation specifies a continuation. It runs only if control reaches it.

The same transfer can be written in three lines.

```hlt
A = 3
B = 0
start = DEC(A, INC(B, start), HALT)
```

Three successful transfers take six steps. The final failed DEC makes seven steps in seven ticks.

## Build from source

The workspace contains the `hlt-core` Rust library and the `hlt-cli` command-line tool. Use Rust 1.93 or later with Cargo. The first build needs access to the locked dependencies.

```sh
cargo build --release --locked
cargo run --locked -p hlt-cli -- run examples/transfer.hlt --trace
cargo test --workspace --locked
cargo doc --no-deps -p hlt-core
```

The executable is `target/release/hlt` or `target/release/hlt.exe`. For a quick benchmark, run `python benchmarks/run.py --case race-16 --runs 1` with Python 3.11+ and GNU time on Linux.

## Five experiments

| Program | What to look for |
|---|---|
| [transfer](examples/transfer.hlt) | A failed DEC still costs a step. |
| [race](examples/race.hlt) | Change the seed and compare the scores. |
| [snapshot](examples/snapshot.hlt) | A simultaneous INC cannot supply a DEC. Both A and Miss end at 1. |
| [ring](examples/ring.hlt) | Time keeps advancing. Use `--ticks 30` to stop with exit code 2. |
| [diverge](examples/diverge.hlt) | One tick commits before infinite expansion. A stays at 1 and the CLI exits with code 3. |

## Scope and further reading

With unbounded counter values and enough time, even the sequential subset can simulate a Turing machine. Real runs have resource limits. The preview supports cycles in a static graph. File calls, dynamic nodes, arrays and devices are outside its scope. The specification may change.

Detailed notes in Chinese cover the [model](spec/model.md), [language](spec/language.md), [zero-time expansion](spec/zero-time.md), [experiments and budgets](spec/experiments.md), [theory audit](research/core-audit.md) and [benchmarks](research/performance.md).

Released under the [MIT License](LICENSE).
