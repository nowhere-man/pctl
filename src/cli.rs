use anyhow::{Result, ensure};
use clap::{Parser, Subcommand};
use dialoguer::{Password, Select};
use std::io::{IsTerminal, Read};

#[derive(Parser)]
#[command(
    name = "pctl",
    version,
    about = "管理 Mihomo、订阅和节点",
    after_help = "终端代理：pctl on / pctl off（由安装脚本注册 Shell 函数）"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// 启动 Mihomo 和系统代理
    Start,
    /// 关闭系统代理并停止 Mihomo
    Stop,
    /// 重启 Mihomo
    Restart,
    /// 查看运行状态
    Status,
    /// 查看最近的内核日志
    Logs,
    /// 管理订阅
    #[command(subcommand)]
    Sub(Sub),
    /// 管理节点名称过滤条件
    #[command(subcommand)]
    Filter(Filter),
    /// 按延迟排序，不切换节点
    Test,
    /// 测速后手动选择
    Select,
    /// 测速并切换到最快节点
    Auto,
    /// 管理 Mihomo 内核
    #[command(subcommand)]
    Core(Core),
    /// 管理可选 GeoIP 数据库
    #[command(subcommand)]
    Geoip(Geoip),
    /// 查看 pctl 版本
    Version,
    /// 更新 pctl
    Update,
    #[command(hide = true)]
    On,
    #[command(hide = true)]
    Off,
    #[command(hide = true)]
    Cleanup,
}

#[derive(Subcommand)]
pub enum Sub {
    /// 输入订阅 URL
    Add,
    /// 列出所有订阅
    List,
    /// 交互选择或按编号切换
    Use { number: Option<u64> },
    /// 直连更新指定订阅，默认更新当前订阅
    Update { number: Option<u64> },
    /// 删除指定订阅
    Remove { number: u64 },
}
#[derive(Subcommand)]
pub enum Filter {
    /// 查看过滤条件
    Show,
    /// 设置忽略大小写的名称正则
    Set { regex: String },
    /// 清除过滤条件
    Clear,
}
#[derive(Subcommand)]
pub enum Core {
    /// 查看内核版本
    Version,
    /// 检查更新
    Check,
    /// 安装最新稳定版
    Install,
    /// 更新内核
    Update,
}
#[derive(Subcommand)]
pub enum Geoip {
    /// 首次下载
    Download,
    /// 更新数据库
    Update,
}

pub fn input_url() -> Result<String> {
    let mut input = String::new();
    if std::io::stdin().is_terminal() {
        input = Password::new().with_prompt("订阅 URL").interact()?;
    } else {
        std::io::stdin().take(8193).read_to_string(&mut input)?;
    }
    ensure!(input.len() <= 8192, "订阅地址过长");
    Ok(input.trim().to_owned())
}

pub fn choose(prompt: &str, items: &[String]) -> Result<Option<usize>> {
    ensure!(!items.is_empty(), "没有可选项");
    ensure!(std::io::stdin().is_terminal(), "请在交互式终端中选择");
    Ok(Select::new()
        .with_prompt(prompt)
        .items(items)
        .default(0)
        .interact_opt()?)
}
