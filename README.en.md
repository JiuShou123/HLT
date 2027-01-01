# HLT

[简体中文](README.md) · English · [Download the preview](https://github.com/JiuShou123/HLT/releases/tag/v0.1.3) · [Try HLT Playground](https://jiushou123.github.io/HLT/) · [Offline HTML](https://github.com/JiuShou123/HLT/raw/refs/heads/main/playground/HLT.html)

HLT is a family of experimental programming languages based on counter machines. It began as part of a programming game that is still in development.

HLT lets multiple execution flows operate on shared counters in discrete time, with random arbitration for competing requests. We call this model SCM-RA (Synchronous Counter Machine with Random Arbitration).

## SCM-RA

SCM-RA is the name we use in this project for a **synchronous counter machine with random arbitration**. It extends a sequential counter machine with `FORK`, which splits an execution flow into two. Multiple flows can act on the same counter in the same tick. When requests compete for a limited supply, the machine uses randomized arbitration. The CLI accepts a seed for replaying experiments, and the Rust library accepts custom random sources. Uniform arbitration assumes independent, uniformly distributed random words.

Even without `FORK`, the sequential subset can simulate a Turing machine given unbounded counter values. The idealized model is therefore Turing complete. In practice, the host's resources and the experiment's budgets limit each run.

The model lets us study how concurrent flows interact and which properties of a computation survive changes in arbitration.

## HLT concepts

| English term | Chinese term | Meaning |
| --- | --- | --- |
| **Node** | **节点** | A counter holding a nonnegative integer |
| **Operation** | **操作** | An action that changes a counter or controls execution |
| **Execution flow** | **执行流** | A computation that follows successive operations through the control graph |
| **Tick** | **拍** | The smallest unit of simulated time |
| **Step** | **微步** | One execution of INC or DEC |
| Operation successor | 操作后继 | A control target specified by the current operation |
| Operation alias | 操作别名 | A name that refers to an operation |
| State | 状态 | All node values and the number of flows at each control position |
| Zero time | 零时间 | Control expansion before the first tick and between ticks |
| Control graph | 控制图 | A directed graph linking operations to their successors, possibly with cycles |
| Program | 程序 | Nodes, their initial values, a control graph and an entry point |

## Basic operations

Execution begins at the operation named by `start`, which may resolve through a chain of aliases. `N` denotes a node. Names such as `p`, `yes` and `no` denote successors.

| Operation | Ticks | Steps | Effect |
| --- | ---: | ---: | --- |
| **`INC(N, p)`** | 1 | 1 | Add one unit to N and continue at p. |
| **`DEC(N, yes, no)`** | 1 | 1 | Try to take one unit from N. Continue at yes on success or no on failure. |
| **`FORK(p1, p2)`** | 0 | 0 | Split the current flow into two concurrent flows at p1 and p2. |
| **`HALT`** | 0 | 0 | End the current flow. The program halts when all flows have ended. |

**Only INC and DEC count as steps. Multiple steps can share a tick.** During zero-time expansion, the Rust virtual machine splits flows at `FORK` and removes them at `HALT`. After expansion, each remaining flow executes one `INC` or `DEC`. All changes take effect together at the end of the tick. A failed `DEC` still counts as one step and takes the `no` branch.

Only units present **at the start of the tick** are available to `DEC`. Units added by `INC` become available on the next tick. If demand exceeds supply, arbitration selects the successful requests.

> **Randomized arbitration**
>
> Suppose a node starts a tick with $n$ units and receives $i$ INC requests and $d$ DEC requests. The number of successful DEC requests is
>
> $$
> s=\min(n,d)
> $$
>
> The machine selects a uniformly random subset of $s$ DEC requests to succeed. The others fail. The node ends the tick with
>
> $$
> \boxed{n'=n-s+i}
> $$
>
> **For a given initial state and set of requests, the final node values for that tick are fixed. Arbitration can change which successors the flows take.**

## HLT-Core

HLT-Core is the base language for SCM-RA. Each program has finitely many nodes and a finite control graph. The node set stays fixed during execution. The graph may contain cycles.

HLT-Core provides four basic operations and shorthand for writing programs. The compiler translates all shorthand into basic operations and their connections before execution, preserving the model's computational power.

## HLT-Static

HLT-Static extends HLT-Core with multiple files, parameter references, private nodes and static instantiation. An interface file defines a reusable part of a program.

Every valid HLT-Static project can be expanded before execution into a semantically equivalent HLT-Core program. The resulting node set and control graph remain finite and fixed.

## HLT-Dynamic

HLT-Dynamic adds recursive file calls. Each parent instance and call site identifies one child. Returning to the same site in the same parent reuses its private nodes. Recursion changes the parent, so each level has its own state.

The experimental D1 implementation checks whether the current zero-time expansion is finite before collecting requests. By default, `check` and `run` select Core, Static or Dynamic automatically. Recursive file calls select Dynamic. Use `--core`, `--static` or `--dynamic` to choose a layer explicitly.

## Quick start

| Where to run | Supported programs | Getting started |
| --- | --- | --- |
| Browser | Core, Static and Dynamic D1 | [Open Playground](https://jiushou123.github.io/HLT/) or open [HLT.html](playground/HLT.html) locally |
| [0.1.3 preview](https://github.com/JiuShou123/HLT/releases/tag/v0.1.3) | Single-file Core from 0.1.3 | Try the race below |
| Development build | Core, Static and Dynamic D1 | Build the CLI from source for recursion |

### Replay a race

Unpack the archive and open a terminal in the directory containing `examples`. The commands below use Linux syntax. In Windows PowerShell, replace `./hlt` with `.\hlt.exe`.

In [race.hlt](examples/race.hlt), two flows compete for the only unit in A. The winner scores one point on the next tick. The nodes 左 and 右 record the left and right scores.

```hlt
A = 1
左 = 0
右 = 0

start = FORK(DEC(A, INC(左, HALT), HALT), DEC(A, INC(右, HALT), HALT))
```

```sh
./hlt run examples/race.hlt --seed 42
./hlt run examples/race.hlt --seed 2
```

Both runs take **2 ticks and 3 steps**. A reaches zero on the first tick. On the second tick, seed 42 gives the point to the right and seed 2 gives it to the left. Omit `--seed` to use the system random source.

## Run from source

The development version (0.2.0-dev) includes HLT-Core, HLT-Static and HLT-Dynamic. With Rust 1.93 or later and Cargo installed, run this command from the repository root to watch the same race tick by tick.

```sh
cargo run --locked -- run examples/race.hlt --seed 42 --each-tick
```

```text
tick=0 A=1 左=0 右=0
tick=1 A=0 左=0 右=0
tick=2 A=0 左=0 右=1
halted · ticks=2 steps=3
```

### Expand a project

For a multi-file project, specify just the entry file. These commands run [main.hlt](examples/static/basic/main.hlt), expand the project into a standalone HLT-Core file and run that file. Choose a new filename for the export.

```sh
cargo run --locked -- run examples/static/basic/main.hlt
cargo run --locked -- expand examples/static/basic/main.hlt -o flat.hlt
cargo run --locked -- run flat.hlt --core
```

Both runs take **88 ticks and 88 steps** and finish with A = 3, B = 5 and C = D = 8. Open `flat.hlt` to see how the compiler represents each instance's private nodes and operations.

### Follow a recursive call

Run [the lamp example](examples/dynamic/main.hlt) and watch the private nodes whose values differ from their initial values. Four lamps light up and go out in reverse order. After 17 ticks, 深度 (depth) is 0 and 归来 (returns) is 4.

```sh
cargo run --locked -- run examples/dynamic/main.hlt --private --each-tick
```

## Experiments

| Language | Program | What to observe |
| --- | --- | --- |
| HLT-Core | [Transfer](examples/transfer.hlt) | Moving 3 units takes 7 steps, including the final failed DEC. |
| HLT-Core | [Race](examples/race.hlt) | Exactly one of two flows wins the single unit. |
| HLT-Core | [Snapshot](examples/snapshot.hlt) | A unit added this tick cannot be taken immediately. A = 1 and Miss = 1. |
| HLT-Core | [Ring](examples/ring.hlt) | Time keeps advancing. Use `--ticks 30` to limit the run. |
| HLT-Core | [Zero-time divergence](examples/diverge.hlt) | The first tick commits with A = 1. The second tick never begins. |
| HLT-Static | [Two call sites](examples/static/identity/separate.hlt) | Each flow increments its own private node. Both finish at 1. |
| HLT-Static | [One call site](examples/static/identity/shared.hlt) | Both flows increment the same private node. It finishes at 2. |
| HLT-Dynamic | [Lamps](examples/dynamic/main.hlt) | Each recursive level holds its own lamp. |
| HLT-Dynamic | [Tick 2027](examples/dynamic/birthday/main.hlt) | Recursion and FORK complete 4053 steps in 2027 ticks. |

## Build and test

The workspace contains the unified compiler and runtime API `hlt`, the model library `hlt-core`, the static expansion library `hlt-static`, the Dynamic reference machine `hlt-dynamic` and the command-line tool `hlt-cli`. From the repository root, build the executable, run the tests and generate the library documentation.

```sh
cargo build --release --locked
cargo test --workspace --locked
cargo doc --locked --no-deps -p hlt -p hlt-core -p hlt-static -p hlt-dynamic
```

The executable is at `target/release/hlt` or `target/release/hlt.exe`. Library documentation is under `target/doc/`.

## References

| Topic | Documentation |
| --- | --- |
| Model | [State and synchronous transitions](spec/model.md) · [Zero-time expansion](spec/zero-time.md) |
| Language | [HLT-Core syntax and shorthand](spec/language.md) · [HLT-Static interfaces and expansion](spec/static.md) |
| Experiments | [CLI and budgets](spec/experiments.md) · [Resource benchmarks](research/performance.md) |
| Theory | [HLT-Core model](research/core-audit.md) · [HLT-Static expansion equivalence](research/static-audit.md) |

HLT uses the [MIT license](LICENSE). The language specifications are still evolving. See the [changelog](CHANGELOG.md) for version differences.
