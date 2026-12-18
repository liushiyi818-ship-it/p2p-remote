use std::net::{SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use pr_apple::perform_handshake;
use pr_core::ProtocolKind;
use pr_discovery::discover_lan;
use pr_ffi::{DeviceProfile, DeviceStore};
use pr_net::connect_tcp_with_timeout;
use pr_rdp::{RdpConfig, RdpSession, DEFAULT_RDP_PORT};
use pr_ssh::{read_ssh_banner, DEFAULT_SSH_PORT};
use pr_vnc::{negotiate_rfb_3_8, VncConfig, DEFAULT_VNC_PORT};
use tracing::info;

#[derive(Debug, Parser)]
#[command(name = "prdesk", about = "p2p-remote LAN 调试客户端 (M0–M2)")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// 连接到局域网 Mac（Apple 屏幕共享高性能模式）
    Connect {
        /// 主机名或 IP（例如 mac.local 或 192.168.1.10）
        host: String,
        /// 登录用户名
        #[arg(short, long)]
        user: Option<String>,
        /// RFB 端口
        #[arg(short, long, default_value_t = 5900)]
        port: u16,
        /// known_hosts JSON 路径（M0-4 TOFU 公钥固定）
        #[arg(long, default_value = "known_hosts.json")]
        known_hosts: PathBuf,
        /// 强制 H.264 4:2:0（兼容 Android / AMD 硬解）
        #[arg(long, default_value_t = true)]
        h264_only: bool,
    },
    /// 探测局域网 Windows RDP 服务端 X.224 安全协商能力
    ProbeRdp {
        /// 主机名或 IP
        host: String,
        /// 登录用户名（作为 X.224 Cookie）
        #[arg(short, long, default_value = "user")]
        user: String,
        /// RDP 端口
        #[arg(short, long, default_value_t = DEFAULT_RDP_PORT)]
        port: u16,
    },
    /// 探测局域网标准 VNC（RFB 3.8）服务端版本与安全类型
    ProbeVnc {
        /// 主机名或 IP
        host: String,
        /// VNC 端口
        #[arg(short, long, default_value_t = DEFAULT_VNC_PORT)]
        port: u16,
    },
    /// 探测局域网 SSH 服务端 banner（RFC 4253）
    ProbeSsh {
        /// 主机名或 IP
        host: String,
        /// SSH 端口
        #[arg(short, long, default_value_t = DEFAULT_SSH_PORT)]
        port: u16,
    },
    /// 管理本地持久化设备库（JSON，零明文凭据）
    Devices {
        #[command(subcommand)]
        action: DeviceAction,
    },
    /// 列出局域网发现的远程主机（mDNS: _rfb._tcp / _rdp._tcp）
    List {
        /// 扫描超时时间（秒）
        #[arg(short, long, default_value_t = 3)]
        timeout_secs: u64,
    },
}

#[derive(Debug, Subcommand)]
enum DeviceAction {
    /// 列出已保存设备
    List {
        #[arg(long, default_value = "devices.json")]
        file: PathBuf,
    },
    /// 新增或更新设备记录
    Add {
        #[arg(long)]
        id: String,
        #[arg(long)]
        name: String,
        #[arg(long)]
        host: String,
        /// 协议类型：apple | rdp | vnc | ssh
        #[arg(long, default_value = "apple")]
        protocol: String,
        #[arg(long)]
        port: Option<u16>,
        #[arg(long)]
        user: Option<String>,
        #[arg(long, default_value = "默认分组")]
        group: String,
        #[arg(long, default_value_t = true)]
        h264_only: bool,
        #[arg(long, default_value = "devices.json")]
        file: PathBuf,
    },
    /// 按 ID 删除设备
    Remove {
        id: String,
        #[arg(long, default_value = "devices.json")]
        file: PathBuf,
    },
}

fn parse_protocol(raw: &str) -> anyhow::Result<(ProtocolKind, u16)> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "apple" | "rfb-apple" => Ok((ProtocolKind::AppleScreenSharing, 5900)),
        "rdp" => Ok((ProtocolKind::Rdp, DEFAULT_RDP_PORT)),
        "vnc" => Ok((ProtocolKind::Vnc, DEFAULT_VNC_PORT)),
        "ssh" => Ok((ProtocolKind::Ssh, DEFAULT_SSH_PORT)),
        other => anyhow::bail!("unsupported protocol '{other}', expected apple|rdp|vnc|ssh"),
    }
}

fn resolve_addr(host: &str, port: u16) -> anyhow::Result<SocketAddr> {
    format!("{host}:{port}")
        .to_socket_addrs()
        .with_context(|| format!("failed to resolve {host}:{port}"))?
        .next()
        .with_context(|| format!("no socket address resolved for {host}:{port}"))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    match cli.command {
        Commands::Connect {
            host,
            user,
            port,
            known_hosts,
            h264_only,
        } => {
            let addr = resolve_addr(&host, port)?;
            info!(%host, %addr, ?user, ?known_hosts, h264_only, "connecting over LAN TCP");
            let mut stream = connect_tcp_with_timeout(addr, Duration::from_secs(5)).await?;
            let hs = perform_handshake(&mut stream).await?;
            println!(
                "Handshake OK -> server={}.{:03}, negotiated={}.{:03}, security={:?}",
                hs.server_version.major,
                hs.server_version.minor,
                hs.negotiated_version.major,
                hs.negotiated_version.minor,
                hs.selected_security_type
            );
            println!(
                "Next step: complete live type-33 RSA1/SRP-6a exchange & record layer (M0-3/M0-5/M0-6)."
            );
        }
        Commands::ProbeRdp { host, user, port } => {
            let addr = resolve_addr(&host, port)?;
            info!(%host, %addr, %user, "probing RDP X.224 negotiation");
            let mut stream = connect_tcp_with_timeout(addr, Duration::from_secs(5)).await?;
            let cfg = RdpConfig::win11_default(&host, &user);
            let mut session = RdpSession::new(cfg);
            let protocol = session.negotiate_on_stream(&mut stream).await?;
            println!("RDP Probe OK -> {host}:{port}, selected_security={protocol:?}");
        }
        Commands::ProbeVnc { host, port } => {
            let addr = resolve_addr(&host, port)?;
            info!(%host, %addr, "probing VNC RFB 3.8 handshake");
            let mut stream = connect_tcp_with_timeout(addr, Duration::from_secs(5)).await?;
            let cfg = VncConfig::lan_default(&host);
            let sec = negotiate_rfb_3_8(&mut stream, &cfg.preferred_security).await?;
            println!("VNC Probe OK -> {host}:{port}, selected_security={sec:?}");
        }
        Commands::ProbeSsh { host, port } => {
            let addr = resolve_addr(&host, port)?;
            info!(%host, %addr, "probing SSH server banner");
            let mut stream = connect_tcp_with_timeout(addr, Duration::from_secs(5)).await?;
            let banner = read_ssh_banner(&mut stream).await?;
            println!("SSH Probe OK -> {host}:{port}, banner={banner}");
        }
        Commands::Devices { action } => match action {
            DeviceAction::List { file } => {
                let store = DeviceStore::load(&file)?;
                if store.devices.is_empty() {
                    println!("No saved devices in {}.", file.display());
                } else {
                    for d in store.devices {
                        println!(
                            "{}\t{:?}\t{}\t{}:{}\t[{}]",
                            d.id, d.protocol, d.name, d.host, d.port, d.group
                        );
                    }
                }
            }
            DeviceAction::Add {
                id,
                name,
                host,
                protocol,
                port,
                user,
                group,
                h264_only,
                file,
            } => {
                let (proto, default_port) = parse_protocol(&protocol)?;
                let mut store = DeviceStore::load(&file)?;
                store.upsert(DeviceProfile {
                    id: id.clone(),
                    name,
                    host,
                    port: port.unwrap_or(default_port),
                    protocol: proto,
                    username: user,
                    group,
                    h264_only,
                });
                store.save(&file)?;
                println!("Saved device '{id}' -> {}", file.display());
            }
            DeviceAction::Remove { id, file } => {
                let mut store = DeviceStore::load(&file)?;
                if store.remove(&id) {
                    store.save(&file)?;
                    println!("Removed device '{id}' from {}", file.display());
                } else {
                    println!("Device '{id}' not found in {}", file.display());
                }
            }
        },
        Commands::List { timeout_secs } => {
            let hosts = discover_lan(Duration::from_secs(timeout_secs)).await?;
            if hosts.is_empty() {
                println!("No _rfb._tcp / _rdp._tcp hosts discovered within {timeout_secs}s.");
            } else {
                for h in hosts {
                    println!(
                        "{:?}\t{}\t{}:{}",
                        h.protocol, h.instance_name, h.hostname, h.port
                    );
                }
            }
        }
    }
    Ok(())
}
