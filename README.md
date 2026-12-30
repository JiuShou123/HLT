# HLT Core

简体中文 · [English](README.en.md) · [下载预览版](https://github.com/JiuShou123/HLT/releases/tag/v0.1.3)

**同步随机仲裁计数器机 · 0.1.3 研究预览**

HLT Core 是一个**同步多分支计数器机模型**，也是一个**研究离散时间与并发控制理论的编程实验工具**。在串行计数器机的基础上，HLT Core 引入了 `FORK`，让多条执行流能够在同一拍同时执行多条微步，操作共享节点。

对于可能发生的并发冲突，HLT Core 采用**随机仲裁**的处理策略。命令行支持指定种子来重放实验，使用 Rust 库还可以自定义随机源。模型中的均匀仲裁以独立、均匀的随机字为前提。

即使不用 `FORK`，只要时间与空间无界，HLT Core 的串行子集就能模拟图灵机，因此在无界的理想条件下，HLT Core至少具备图灵完备，但实际运行受宿主资源和实验预算限制。

我们非常欢迎爱好者下载本项目，编写并运行自己的 `.hlt` 文件。

## 核心概念

| 中文名称   | 英文名称           | 含义                           |
| ---------- | ------------------ | ------------------------------ |
| **节点**   | **Node**           | **存储一个自然数（含 0）的基本单元**   |
| **操作**   | **Operation**      | **描述计算行为的基本结构**     |
| **执行流** | **Execution Flow** | **沿控制图推进的计算活动**     |
| **拍**     | **Tick**           | **最小的离散时间单位**         |
| **微步**   | **Step**           | **一次 INC 或 DEC 操作的执行** |
| 操作别名 | Operation alias | 用于指代一条操作对象的名称 |
| 状态       | State              | 各节点的值与各操作位置上的执行流数量 |
| 控制图     | Control Graph      | 描述操作之间连接关系的有向图   |
| 程序       | Program            | 节点初始值、控制图及入口的集合 |

## 基础操作

每个程序从 `start` 别名指向的基础操作开始。`N` 表示节点，`p`、`yes`、`no` 等表示后继操作，决定执行流接下来去哪里。

| 指令 | 微步数 | 含义 |
|---|---:|---|
| `INC(N, p)` | 1 | 给 N 加一，转到 p |
| `DEC(N, yes, no)` | 1 | 尝试从 N 取走一个单位。成功则减一并转到 yes，失败则转到 no |
| `FORK(p1, p2)` | 0 | 将当前执行流分成两路，分别转到 p1 和 p2 |
| `HALT` | 0 | 结束当前执行流。所有执行流都结束时，程序才停机 |

**同一拍可以包含多个微步。** 每条执行流遇到 `FORK` 就立即分裂，遇到 `HALT` 就立即结束，两者都不耗时。零时间展开完成后，每条剩余的执行流在本拍执行一次 `INC` 或 `DEC`，拍末统一提交。即使 `DEC` 失败，也计一个微步。

能取走多少个单位取决于节点的**拍初值**。同拍 `INC` 新增的单位要到下一拍才能取走。若拍初的单位不够分，仲裁决定哪些 `DEC` 成功。

## 衍生指令

下面的写法都在编译时转换为基础指令及其连线，不会额外消耗拍或微步。

**双参数 DEC**：

如果只想尝试减一，不关心成功与否，可以省略第三个参数。`DEC(N, p)` 等价于 `DEC(N, p, p)`。

```hlt
A = 0
start = DEC(A, HALT)
```

即使 A 已经为零，这个程序仍会运行 1 拍、执行 1 个微步，最后 A 仍为零。

**NEXT 与操作别名**：

`NEXT` 指向下一条操作，跳过空行、注释和节点声明。没有下一条操作时，编译器会报错。缩进只影响排版，换行不会自动让执行流顺延。

```hlt
A = 3
B = 0

start = move
move = DEC(A, NEXT, HALT)
    INC(B, move)
```

这里 `start` 是 `move` 的别名，两个名字指向同一条 `DEC`。只写 `start = start` 这样的循环别名会编译失败，因为它没有指向具体操作。`DEC` 成功时，执行流沿 `NEXT` 转到下一行的 `INC`，给 B 加一后再回到 `move`。

**嵌套操作**：

也可以把后继操作直接写在参数里。上面的搬运程序可以简写成

```hlt
A = 3
B = 0

start = DEC(A, INC(B, start), HALT)
```

只有 `DEC` 成功，下一拍才会执行里面的 `INC`。两种写法都要搬运三次，最后一次 `DEC` 因 A 已为零而失败，共计 7 拍、7 微步。若同一行里有多个 `NEXT`，无论嵌套多深，它们都指向该行之后的第一条操作。

## 从源码构建

源码工作区包含独立的 Rust 库 `hlt-core` 和命令行工具 `hlt-cli`。需要 Rust 1.93 或更高版本以及 Cargo。首次构建需要能获取锁文件中的依赖。

```sh
cargo build --release --locked
cargo run --locked -p hlt-cli -- run examples/transfer.hlt --trace
cargo test --workspace --locked
cargo doc --no-deps -p hlt-core
```

构建产物位于 `target/release/hlt` 或 `target/release/hlt.exe`。库可以单独构建。无需安装游戏或桌面界面。

## 两个执行流，一个单位

```hlt
A = 1
左 = 0
右 = 0

start = FORK(DEC(A, INC(左, HALT), HALT), DEC(A, INC(右, HALT), HALT))
```

两路同时尝试从 A 取走一个单位，成功的一路给自己记一分。第一拍后，A 一定为零。第二拍后，左、右恰有一方得一分。两次实验都用 2 拍、3 步，赢家却可以不同。

下载本地预览包后解压，在解压目录打开终端。Linux 下运行

```sh
./hlt run examples/race.hlt --seed 42
./hlt run examples/race.hlt --seed 2
```

Windows PowerShell 下运行

```powershell
.\hlt.exe run examples\race.hlt --seed 42
.\hlt.exe run examples\race.hlt --seed 2
```

在本版参考实现中，42 对应右胜，2 对应左胜。去掉种子后使用系统随机源。加上 `--trace` 可以查看每拍提交了哪些操作。

## 五个实验

| 程序 | 观察问题 | 预期 |
|---|---|---|
| [transfer](examples/transfer.hlt) | 搬运三个单位为什么需要七步？ | 最后一次 DEC 尝试失败也计步 |
| [race](examples/race.hlt) | 两个请求争一个单位，谁赢？ | 2 拍 3 步，只有一名赢家 |
| [snapshot](examples/snapshot.hlt) | 同拍新增的单位能立即取走吗？ | A = 1，Miss = 1 |
| [ring](examples/ring.hlt) | 不停机的程序能否一直推进？ | 加上 `--ticks 30` 观察，退出码 2 |
| [diverge](examples/diverge.hlt) | 不停机与时间停滞有何区别？ | 提交一拍后发散，A = 1，退出码 3 |

## 资料

- [计算模型](spec/model.md)给出状态、一步与一拍、随机仲裁和数值守恒关系。
- [单文件语法](spec/language.md)说明声明、跳转、NEXT 和嵌套操作。
- [零时间展开](spec/zero-time.md)证明判定条件，说明实现为何能区分时间停滞和资源不足。
- [实验指南](spec/experiments.md)记录命令行、随机序列、资源上限、退出码和验证方法。

## 范围

本版固定节点集合。允许操作图有环，文件调用、动态存储、数组和设备均不在范围内。版本号标记实现预览，规范尚未冻结。项目采用 [MIT 许可证](LICENSE)。
