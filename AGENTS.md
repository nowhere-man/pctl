# pctl

按任务查 [设计文档](docs/DESIGN.md) 对应小节。下表为规划中的入口，Rust 路径相对 `src/`。新增或移除命令时同步 [README](README.md) 的用法和命令树。

| 任务 | 优先阅读 |
| --- | --- |
| 参数、交互、输出 | `cli.rs` |
| 启停顺序、桌面代理 | `app/lifecycle.rs`、`desktop.rs`，第 5、6 节 |
| 订阅直连、解析与主组 | `subscription/fetch.rs`、`subscription/profile.rs`，第 4 节 |
| 过滤、测速与排序 | `node/filter.rs`、`node/latency.rs` |
| 配置切换、回滚、持久化 | `app/activate.rs`、`state.rs`，第 3、4 节 |
| 内核配置、通信、进程 | `mihomo/config.rs`、`mihomo/client.rs`、`mihomo/process.rs` |
| 内核、自身、GeoIP 更新 | `core.rs`、`update.rs`、`geoip.rs`，共享下载在 `download.rs` |
| 安装、终端开关 | 根目录 `install.sh`，第 6 节 |

跨模块操作由 `app` 协调，持久化状态只经 `state` 写入。调整模块接口先核对第 2 节的依赖方向。保持订阅直连、本机监听和 TUN 关闭。测试用虚构订阅和隔离环境。

按第 7 节选择可观察的验收结果。修复缺陷先复现，改动后验证同一用例。已有 Cargo 工程时先运行相关测试，确认实际执行了目标用例，再运行 `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` 和 `cargo test`。报告未验证项。比较 Agent 维护成本时使用第 8 节。
