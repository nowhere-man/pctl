# proxyctl (pctl)

在 Linux amd64 和 macOS arm64 终端管理 Mihomo、订阅和代理节点。

## 安装

```sh
curl -fsSL https://raw.githubusercontent.com/nowhere-man/pctl/master/install.sh | sh
```

脚本按平台校验并安装 pctl 和 Mihomo 到 `~/.local/bin/`，配置保存在 `~/.config/pctl/`。安装后重新打开 Bash 或 Zsh 终端，或重新登录 SSH。

- **Linux amd64** 使用 systemd 用户会话和 GNOME 桌面代理。
- **macOS arm64** 使用登录用户的 launchd 和默认网络服务的 HTTP、HTTPS 代理，可能需要网络设置权限。

## 快速开始

```sh
pctl sub add  # 添加订阅
pctl start    # 开启系统代理
```

订阅需返回含节点、策略组和分流规则的 Clash/Mihomo YAML，末尾的 `MATCH` 应指向可手选节点的策略组。首次启动自动测速并选择最快可用节点。

## 启停与状态

| 命令 | 用法 |
| --- | --- |
| `pctl start` | 启动 Mihomo，开启系统代理 |
| `pctl stop` | 关闭系统代理，停止 Mihomo |
| `pctl restart` | 重启 Mihomo，开启系统代理 |
| `pctl status` | 查看内核、系统代理、当前订阅和节点 |
| `pctl logs` | 查看 Mihomo 日志 |

## 终端代理（可选）

仅在需要代理的终端中执行。

```sh
pctl on     # 当前终端注入代理变量
pctl off    # 清除当前终端的代理变量
```

只有从当前 Shell 启动的子进程会继承这些变量。独立打开的新终端和新 SSH 会话不继承本次设置。

## 订阅管理

首份订阅自动启用。`pctl sub use` 保存当前订阅，后续更新、测速和选节点默认只操作这份订阅。

| 命令 | 用法 |
| --- | --- |
| `pctl sub add` | 输入 URL 添加订阅 |
| `pctl sub list` | 查看订阅列表 |
| `pctl sub use` | 从列表中选择当前订阅 |
| `pctl sub use <number>` | 将选择的订阅设为当前订阅 |
| `pctl sub update` | 更新当前订阅 |
| `pctl sub update <number>` | 更新选择的订阅 |
| `pctl sub remove <number>` | 删除选择的订阅 |

## 节点过滤

```sh
pctl filter set 'KR|JP|TW|台湾|日本|韩国'  # 设置或替换名称过滤条件
pctl filter show                          # 查看当前条件
pctl filter clear                         # 清除过滤条件
```

条件自动保存，所有订阅共用。匹配忽略大小写，`|` 表示任选其一。

## 测速与选节点

| 命令 | 用法 |
| --- | --- |
| `pctl test` | 按延迟从低到高列出节点，保持当前选择 |
| `pctl select` | 测速后手动选择节点 |
| `pctl auto` | 测速并切换到延迟最低的可用节点 |

## 版本与更新

| 命令 | 用法 |
| --- | --- |
| `pctl version` | 查看 pctl 版本 |
| `pctl update` | 更新 pctl |
| `pctl core version` | 查看 Mihomo 版本 |
| `pctl core check` | 检查 Mihomo 更新 |
| `pctl core install` | 安装 Mihomo 最新稳定版 |
| `pctl core update` | 更新 Mihomo |

## GeoIP（可选）

缺少数据库时跳过依赖 IP 归属地的规则，其余规则照常匹配。

```sh
pctl geoip download   # 下载并启用 GeoIP 数据库
pctl geoip update     # 更新数据库
```

## 完整的命令列表

```text
pctl
├── start                   启动 Mihomo 并开启系统代理
├── stop                    关闭系统代理并停止 Mihomo
├── restart                 重启 Mihomo 并开启系统代理
├── status                  查看内核、系统代理、当前订阅和节点
├── logs                    查看 Mihomo 日志
├── on                      在当前终端启用代理
├── off                     清除当前终端代理
├── sub                     订阅管理
│   ├── add                 按提示输入订阅 URL
│   ├── list                查看订阅列表
│   ├── use [number]        交互选择或按编号切换当前订阅
│   ├── update [number]     更新当前订阅或指定编号的订阅
│   └── remove <number>     删除指定编号的订阅
├── filter                  节点过滤
│   ├── set <regex>         设置节点名称正则表达式
│   ├── show                查看过滤条件
│   └── clear               清除过滤条件
├── test                    测速并按延迟升序列出节点
├── select                  测速后手动选择节点
├── auto                    测速并切换到延迟最低的可用节点
├── core                    Mihomo 内核管理
│   ├── version             查看内核版本
│   ├── check               检查内核更新
│   ├── install             安装最新稳定版内核
│   └── update              更新内核
├── geoip                   GeoIP 数据库管理（可选）
│   ├── download            下载并启用数据库
│   └── update              更新数据库
├── version                 查看 pctl 版本
└── update                  更新 pctl
```

`[number]` 为可选的订阅编号，`<number>` 为必填的订阅编号，`<regex>` 为必填的正则表达式。

## 说明

- 启动时开启系统代理，不启用 TUN 或透明代理。浏览器需使用系统代理设置。
- HTTP 和 SOCKS5 共用 `127.0.0.1:7890`，仅允许本机访问。
- 不修改系统路由、DNS、防火墙或 Tailscale、SSH、RDP 的配置。
- 使用规则模式（`rule`），沿用当前订阅的分流规则，只切换主策略组的节点。
- 添加和更新订阅始终直连，不依赖代理节点。
- `pctl on` 和 `pctl off` 只修改 `http_proxy`、`https_proxy` 和 `no_proxy`，不修改 `all_proxy`。
- pctl 不常驻后台，Mihomo 不随系统启动。
- 启动会覆盖当前 HTTP 和 HTTPS 代理地址，停止时关闭指向 Mihomo 的系统代理。异常退出后可执行 `pctl stop` 清理残留设置。

[设计文档](docs/DESIGN.md) · [MIT](LICENSE)
