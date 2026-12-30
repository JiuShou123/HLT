# HLT Core

[简体中文](README.md) · English · [Download the preview](https://github.com/JiuShou123/HLT/releases/tag/v0.1.3)

**Synchronous counter machine with randomized arbitration · 0.1.3 research preview**

HLT Core is a **synchronous counter machine with multiple execution flows** and a **programming tool for experiments in discrete time and concurrency control**. It extends the sequential counter machine with `FORK`, which allows multiple flows to operate on shared counters in the same tick.

HLT Core uses **randomized arbitration** to resolve contention. The command line accepts a seed for replaying experiments, and the Rust library lets you supply a custom random source. Uniform arbitration assumes independent, uniformly distributed random words.

Even without `FORK`, the sequential subset can simulate a Turing machine given unbounded time and counter values. The idealized model is therefore Turing complete. In practice, the host's resources and the budgets you set for each experiment limit what you can run.

We invite you to download HLT Core and write and run your own `.hlt` programs.

## Core concepts

| English term | Chinese term | Meaning |
|---|---|---|
| **Node** | **节点** | **A counter holding a natural number, including zero.** |
| **Operation** | **操作** | **A basic unit of computational behavior.** |
| **Execution flow** | **执行流** | **A path of execution through the control graph.** |
| **Tick** | **拍** | **The smallest unit of simulated time.** |
| **Step** | **微步** | **One execution of INC or DEC.** |
| Operation alias | 操作别名 | A name that refers to an operation. |
| State | 状态 | The value of each node and the number of flows at each control position. |
| Control graph | 控制图 | A directed graph connecting operations to their successors. |
| Program | 程序 | The initial node values, control graph and entry point. |

## Basic operations

Execution begins at the operation named by `start`. In the table, `N` denotes a node. Names such as `p`, `yes` and `no` denote successor operations that determine where a flow goes next.

| Instruction | Steps | Effect |
|---|---:|---|
| `INC(N, p)` | 1 | Add one to N and continue at p. |
| `DEC(N, yes, no)` | 1 | Try to take one unit from N. On success, subtract one and continue at yes. On failure, continue at no. |
| `FORK(p1, p2)` | 0 | Split the current flow into two flows that continue at p1 and p2. |
| `HALT` | 0 | End the current flow. The machine halts when all flows have ended. |

**One tick can contain multiple steps.** A flow splits immediately at `FORK` and ends immediately at `HALT`. Both take zero time. Once this zero-time expansion finishes, each remaining flow executes one `INC` or `DEC`. All requests commit together at the end of the tick. Even a failed `DEC` counts as one step.

The **value at the start of the tick** determines how many units are available. Units added by `INC` become available on the next tick. If there are too few units to satisfy all requests, arbitration determines which `DEC` requests succeed.

## Derived instructions

The compiler translates the following forms into basic operations and connections between them. They add no extra ticks or steps.

**Two-argument DEC**

If you want to try a decrement and continue at the same operation regardless of the outcome, omit the third argument. `DEC(N, p)` is equivalent to `DEC(N, p, p)`.

```hlt
A = 0
start = DEC(A, HALT)
```

Even though A starts at zero, this program takes one tick and one step. A remains zero.

**NEXT and operation aliases**

`NEXT` refers to the next operation, skipping blank lines, comments and node declarations. If there is no following operation, compilation fails. Indentation affects only formatting. A line break alone never transfers control.

```hlt
A = 3
B = 0

start = move
move = DEC(A, NEXT, HALT)
    INC(B, move)
```

Here `start` is an alias for `move`. Both names refer to the same `DEC`. An alias cycle such as `start = start` fails to compile because it never resolves to an operation. When `DEC` succeeds, the flow follows `NEXT` to the `INC` on the next line, increments B and returns to `move`.

**Nested operations**

You can also write a successor operation directly inside an argument. The same transfer program then fits in three lines.

```hlt
A = 3
B = 0

start = DEC(A, INC(B, start), HALT)
```

The inner `INC` runs on the next tick only if `DEC` succeeds. Both versions transfer three units. The final `DEC` fails because A is empty, bringing the total to seven ticks and seven steps. All occurrences of `NEXT` on the same line refer to the first operation after that line, regardless of nesting depth.

## Build from source

The workspace contains the standalone Rust library `hlt-core` and the command-line tool `hlt-cli`. You need Rust 1.93 or later and Cargo. The first build needs access to the dependencies listed in the lockfile.

```sh
cargo build --release --locked
cargo run --locked -p hlt-cli -- run examples/transfer.hlt --trace
cargo test --workspace --locked
cargo doc --no-deps -p hlt-core
```

The executable is `target/release/hlt` or `target/release/hlt.exe`. You can build the library independently. No game or desktop interface is required.

## Two execution flows, one unit

```hlt
A = 1
左 = 0
右 = 0

start = FORK(DEC(A, INC(左, HALT), HALT), DEC(A, INC(右, HALT), HALT))
```

Both flows try to take the only unit from A at the same time. The winner scores one point. After the first tick, A is always zero. After the second, exactly one side has scored. Two runs can have different winners even though both take two ticks and three steps.

Download and extract the preview archive for your platform. Open a terminal in the directory containing the executable.

**Linux**

```sh
./hlt run examples/race.hlt --seed 42
./hlt run examples/race.hlt --seed 2
```

**Windows PowerShell**

```powershell
.\hlt.exe run examples\race.hlt --seed 42
.\hlt.exe run examples\race.hlt --seed 2
```

In this version, seed 42 gives the point to the right (右) and seed 2 to the left (左). Omit the seed to use system randomness. Add `--trace` to see the operations committed on each tick.

## Five experiments

| Program | Question | Expected result |
|---|---|---|
| [transfer](examples/transfer.hlt) | Why does moving three units take seven steps? | The final failed DEC counts as a step. |
| [race](examples/race.hlt) | Who wins when two flows compete for one unit? | Two ticks, three steps and one winner. |
| [snapshot](examples/snapshot.hlt) | Can a flow take a unit added during the same tick? | A = 1, Miss = 1. |
| [ring](examples/ring.hlt) | Can time keep advancing indefinitely? | With `--ticks 30`, the CLI stops at the budget and exits with code 2. |
| [diverge](examples/diverge.hlt) | How does an infinite run differ from a stalled clock? | One tick commits before zero-time divergence. A = 1, exit code 3. |

## Resources

The detailed notes below are in Chinese.

- [Computational model](spec/model.md) defines states, steps, ticks, randomized arbitration and the counter balance equation.
- [Single-file syntax](spec/language.md) covers declarations, jumps, NEXT and nested operations.
- [Zero-time expansion](spec/zero-time.md) proves the detection criterion and distinguishes stalled time from resource exhaustion.
- [Experiment guide](spec/experiments.md) covers the CLI, random sequences, resource limits, exit codes and verification.

For additional results, see the [theory audit](research/core-audit.md) and [benchmarks](research/performance.md).

## Scope

The set of nodes is fixed in this version. Control graphs may contain cycles. File calls, dynamic storage, arrays and devices are outside the scope of Core. The version number identifies a preview of the implementation. The specification may change. HLT Core is available under the [MIT License](LICENSE).
