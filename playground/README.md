# HLT Playground

[在线运行](https://jiushou123.github.io/HLT/) · [下载离线版](https://github.com/JiuShou123/HLT/raw/refs/heads/main/playground/HLT.html)

直接在浏览器打开 `HLT.html` 即可离线使用。无需安装 Rust、Node.js 或启动服务器。在线版也可以点击左上角 HLT 下载同一份 HTML。

选一个示例，按 Ctrl+Enter 编译、F10 单拍或 F5 运行。点击「展开」查看 Static 展开后的 Core 源码。默认使用 SplitMix64 和种子 42，可用命令行参数 `--seed 42` 对照。

## 工程与数据

文件在浏览器内处理。编辑器使用 localStorage 自动保存，在线版和本地 HTML 各自保存，清除站点数据可能丢失工程。请用 Ctrl+S 导出 ZIP 或 JSON，再通过「另开工程」迁移。普通文件和文件夹导入会合入当前工程。

Rust 内核编译为 WebAssembly，在 Web Worker 内逐拍执行。浏览器适配层用工程内的虚拟文件系统解析引用，不读取宿主机的库目录。展开预算为 2 MiB、1024 个实例，最多显示 4096 个节点，执行流上限为 16384。回放记录按节点数保留最近 130 至 2048 帧。

## 从源码构建

从仓库根目录执行，推荐 Rust 1.93、Python 3.10+、Node.js 20 和 npm。首次构建需要联网获取依赖。

```sh
rustup target add wasm32-unknown-unknown
cargo build --release --locked -p hlt-cli
cd playground
npm ci
python3 build.py
node compare.cjs ../target/release/hlt
```

Windows 上将最后的程序路径改为 `../target/release/hlt.exe`。对照脚本比较网页与原生命令行的逐拍节点值，每次最多运行 100 拍。

构建脚本在 `.build/` 中适配仓库内的 hlt-core 和 hlt-static 副本，生成单文件 `HLT.html`。更改源码后请重新构建并提交 HTML。主分支更新该文件时，Pages 工作流会发布同一份文件。Lucide 图标许可见 [src/lucide.LICENSE](src/lucide.LICENSE)，其他运行时依赖许可随页面内嵌。
