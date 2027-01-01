# HLT

简体中文 · [English](README.en.md) · [下载预览版](https://github.com/JiuShou123/HLT/releases/tag/v0.1.3) · [在线体验 Playground](https://jiushou123.github.io/HLT/) · [下载离线 HTML](https://github.com/JiuShou123/HLT/raw/refs/heads/main/playground/HLT.html)

HLT 是一门基于计数器机的实验性编程语言系列，起源于一款编程游戏的开发过程（暂未上线）。

HLT 采用多分支同步执行与随机仲裁机制，允许多个执行流在离散时间下并行操作共享节点。为了便于描述，我们将这套计算模型称为 SCM-RA（Synchronous Counter Machine with Random Arbitration）。

## SCM-RA

SCM-RA 是本项目提出的一个**同步随机仲裁计数器机模型**，并非学术界的正式模型。在串行计数器机的基础上，SCM-RA 引入了 `FORK` 操作，能够分裂多条执行流，让多条执行流**同拍并行**执行，零时间展开后每条剩余的执行流在一拍内执行一个微步，不同执行流可以访问同一个节点。对于可能发生的并发冲突，SCM-RA 采用**随机仲裁**的处理策略。命令行支持指定随机种子来重放实验，使用 Rust 库还可以自定义随机源。模型中的均匀仲裁以独立、均匀的随机字为前提。

即使不使用 `FORK`，SCM-RA 的串行子集也能够在计数器取值无界的理想条件下模拟图灵机，因此 SCM-RA 具有图灵完备性，但实际运行受宿主机资源和实验预算限制。

本模型希望探索多分支计数器机的潜力，以及并发控制理论的研究。

## HLT 核心概念

| 中文名称   | 英文名称            | 含义                                     |
| ---------- | ------------------- | ---------------------------------------- |
| **节点**   | **Node**            | **存储一个非负整数的基本单元**           |
| **操作**   | **Operation**       | **改变节点数值或控制执行流的基本行为**   |
| **执行流** | **Execution Flow**  | **沿操作后继关系逐拍推进的计算过程**     |
| **拍**     | **Tick**            | **最小的离散时间单位**                   |
| **微步**   | **Step**            | **一次 INC 或 DEC 操作的执行**           |
| 操作后继   | Operation Successor | 由当前操作所指定的下一条操作             |
| 操作别名   | Operation Alias     | 用于指代一条操作的名称                   |
| 状态       | State               | 各节点的数值与各操作位置上的执行流数量   |
| 零时间     | Zero Time           | 首拍前与两拍之间用于计算跳转逻辑的过程   |
| 控制图     | Control Graph       | 描述操作之间连接关系的有向图（可能有环） |
| 程序       | Program             | 由节点及其初值、控制图和入口组成的结构   |

## HLT 基础操作

执行从 `start` 指向的入口开始，允许链式别名。`N` 表示节点，`p`、`yes`、`no` 等表示后继操作。

| 操作                  | 拍数  | 微步数 | 含义                                                         |
| --------------------- | ----- | -----: | ------------------------------------------------------------ |
| **`INC(N, p)`**       | **1** |  **1** | **将节点 N 的值增加一个单位，转到 p 操作**                   |
| **`DEC(N, yes, no)`** | **1** |  **1** | **尝试从节点 N 取走一个单位。成功时转到 `yes`，失败时转到 `no`。** |
| **`FORK(p1, p2)`**    | **0** |  **0** | **将当前执行流分成两路，并行执行 p1 操作与 p2 操作**         |
| **`HALT`**            | **0** |  **0** | **结束当前执行流。当所有执行流都结束时，程序停机**           |

**只有 INC 与 DEC 操作消耗拍数与微步数，同一拍可以包含多个微步并发执行**。每条执行流遇到 `FORK` 就立即分裂，遇到 `HALT` 就立即结束，两者都是在零时间由 Rust 虚拟机处理，不消耗拍与微步。零时间展开完成后，每条剩余的执行流在本拍执行一次 `INC` 或 `DEC`，拍末统一提交。即使 `DEC` 因并发冲突而失败，也计一个微步，走 no 分支。

对于并发冲突的节点，能取走多少个单位取决于节点的**拍初值**。同拍 `INC` 新增的单位要到下一拍才能取走。若拍初的单位不够分，仲裁决定哪些 `DEC` 成功。

> **随机仲裁的执行逻辑**：
>
> 设某节点拍初值为 $n$，本拍收到 $i$ 个 INC 请求和 $d$ 个 DEC 请求，则成功的 DEC 数量为：
>
> $$
> s=\min(n,d)
> $$
>
> 从所有 DEC 请求中等概率选取 $s$ 个请求成功，其余请求失败。节点拍末值为：
>
> $$
> \boxed{n'=n-s+i}
> $$
>
> **给定拍初状态和请求集合，拍末节点数值唯一确定，后继执行流可能因随机仲裁而不同。**

## HLT-Core

HLT-Core 是 SCM-RA 的基础编程语言。一个程序由有限个节点和一张有限控制图组成，运行期间节点集合固定，控制图允许存在环。

HLT-Core 提供四条基础操作以及用于简化程序书写的衍生语法。所有衍生语法均可在执行前转换为基础操作及其连接关系，不引入额外的计算能力。

## HLT-Static

HLT-Static 在 HLT-Core 的基础上引入多文件、参数引用、私有节点和静态实例化，使程序能够以接口文件的形式组织和复用。

每个合法的 HLT-Static 工程均可在执行前展开为一个语义等价的 HLT-Core 程序。展开后的节点集合与控制图仍然有限且固定。

## HLT-Dynamic

HLT-Dynamic 允许文件递归调用。每个父实例中的每一处调用都对应一个子实例。回到同一父实例的同一处调用，会沿用原来的私有节点。递归进入下一层时，父实例变化，下一层也就有了自己的私有节点。

实验版 D1 在收集请求前判定本轮零时间展开能否结束。`check` 和 `run` 默认在 Core、Static 和 Dynamic 之间自动选择，遇到递归文件调用时使用 Dynamic。也可以用 `--core`、`--static` 或 `--dynamic` 指定层次。

## 快速开始

| 运行环境 | 支持范围 | 从哪里开始 |
| --- | --- | --- |
| 浏览器 | Core、Static、Dynamic D1 | [打开 Playground](https://jiushou123.github.io/HLT/) 或在本地打开 [HLT.html](playground/HLT.html) |
| [预览包 0.1.3](https://github.com/JiuShou123/HLT/releases/tag/v0.1.3) | 该版本的单文件 Core | 直接运行下方的竞争实验 |
| 源码开发版 | Core、Static、Dynamic D1 | 按下文从源码运行，可尝试递归 |

### 用预览包重放一场竞争

解压后，在包含 `examples` 的目录打开终端。运行 [race.hlt](examples/race.hlt)，用两个种子重放同一场竞争。

```sh
# Windows
.\hlt.exe run examples/race.hlt --seed 42
.\hlt.exe run examples/race.hlt --seed 2

# Linux
./hlt run examples/race.hlt --seed 42
./hlt run examples/race.hlt --seed 2
```

两条执行流同时尝试取走 A 中唯一的单位，成功的一方在下一拍为自己加一分。

两次运行都消耗 **2 拍、3 微步**。第一拍结束时，A 的值均为 0。第二拍结束时，种子 42 对应右方得分，种子 2 对应左方得分。去掉 `--seed` 可使用系统随机源。

## 从源码运行

源码开发版（0.2.0-dev）包含 HLT-Core、HLT-Static 和 HLT-Dynamic。使用 Rust 1.93 或更高版本及 Cargo，在仓库根目录执行以下命令，即可逐拍观察同一场竞争。

```sh
cargo run --locked -- run examples/race.hlt --seed 42 --each-tick
```

```text
tick=0 A=1 左=0 右=0
tick=1 A=0 左=0 右=0
tick=2 A=0 左=0 右=1
halted · ticks=2 steps=3
```

### 展开一个多文件工程

对于多文件工程，只需指定入口文件。下面先运行 [main.hlt](examples/static/basic/main.hlt)，再将整个工程展开为独立的 HLT-Core 文件并运行。导出时需使用尚不存在的文件名。

```sh
cargo run --locked -- run examples/static/basic/main.hlt
cargo run --locked -- expand examples/static/basic/main.hlt -o flat.hlt
cargo run --locked -- run flat.hlt --core
```

两次运行都消耗 **88 拍、88 微步**，最终 A = 3，B = 5，C = D = 8。可直接打开 `flat.hlt`，查看各个接口实例的私有节点与操作如何展开。

### 观察一次递归

运行[点灯程序](examples/dynamic/main.hlt)。`--private` 会列出偏离初值的子实例节点。四盏灯逐层点亮，再按相反的顺序熄灭。第 17 拍结束时，深度 = 0，归来 = 4。

```sh
cargo run --locked -- run examples/dynamic/main.hlt --private --each-tick
```

## 实验示例

| 语言       | 程序                                                  | 观察结果                                            |
| ---------- | ----------------------------------------------------- | --------------------------------------------------- |
| HLT-Core   | [搬运](examples/transfer.hlt)                         | 搬运 3 个单位消耗 7 微步，最后一次失败的 DEC 也计步 |
| HLT-Core   | [竞争](examples/race.hlt)                             | 两条执行流争夺 1 个单位，恰有一方得分               |
| HLT-Core   | [拍初快照](examples/snapshot.hlt)                     | 同拍新增的单位无法立即取走，最终 A = 1，Miss = 1    |
| HLT-Core   | [持续运行](examples/ring.hlt)                         | 时间持续推进，可用 `--ticks 30` 限制运行拍数        |
| HLT-Core   | [零时间发散](examples/diverge.hlt)                    | 第一拍提交后 A = 1，第二拍无法开始                  |
| HLT-Static | [两个调用位置](examples/static/identity/separate.hlt) | 两条执行流各自修改一个私有节点，两个节点的值均为 1  |
| HLT-Static | [同一调用位置](examples/static/identity/shared.hlt)   | 两条执行流修改同一个私有节点，节点的值为 2          |
| HLT-Dynamic | [递归点灯](examples/dynamic/main.hlt) | 每层拥有自己的灯，回程时逆序熄灭 |
| HLT-Dynamic | [第 2027 拍](examples/dynamic/birthday/main.hlt) | 递归与分裂共消耗 2027 拍、4053 微步 |

## 构建与测试

工作区包含统一编译与执行接口 `hlt`、计算模型库 `hlt-core`、静态展开库 `hlt-static`、动态参考机 `hlt-dynamic` 和命令行工具 `hlt-cli`。在仓库根目录依次构建、测试并生成库文档。

```sh
cargo build --release --locked
cargo test --workspace --locked
cargo doc --locked --no-deps -p hlt -p hlt-core -p hlt-static -p hlt-dynamic
```

可执行文件位于 `target/release/hlt` 或 `target/release/hlt.exe`。库文档位于 `target/doc/`。

## 参考资料

| 主题       | 文档                                                         |
| ---------- | ------------------------------------------------------------ |
| 计算模型   | [状态与同步转移](spec/model.md) · [零时间展开](spec/zero-time.md) |
| 语言规范   | [HLT-Core 语法与衍生操作](spec/language.md) · [HLT-Static 接口与静态展开](spec/static.md) |
| 实验与测试 | [命令行与实验预算](spec/experiments.md) · [资源测试报告](research/performance.md) |
| 理论审查   | [HLT-Core 计算模型](research/core-audit.md) · [HLT-Static 展开等价性](research/static-audit.md) |

项目采用 [MIT 许可证](LICENSE)。当前语言规范尚未冻结，各版本差异见[更新日志](CHANGELOG.md)。
