use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use pr_apple::perform_handshake;
use pr_core::{CoreError, ProtocolKind};
use pr_discovery::discover_lan;
use pr_ffi::{DeviceProfile, DeviceStore};
use pr_media::{open_default_sink, platform_audio_backend, AudioFrame, AudioSink, AudioVolume};
use pr_net::connect_tcp_with_timeout;
use pr_p2p::{
    connect_guest, connect_host, run_guest_tunnel, run_host_tunnel, GuestConfig, HostConfig,
    P2pServer, P2pServerConfig,
};
use pr_rdp::{RdpConfig, RdpSession, RdpSessionEvent, DEFAULT_RDP_PORT};
use pr_ssh::{read_ssh_banner, SshAuth, SshClient, SshConfig, TunnelSpec, DEFAULT_SSH_PORT};
use pr_vnc::{
    negotiate_rfb_3_8, Framebuffer, RsaAesServerKey, VncAuthConfig, VncConfig, VncCredentials,
    VncEncoding, VncEvent, VncSecurityType, VncTcpClient, VncTlsConfig, DEFAULT_VNC_PORT,
};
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
    /// 连接 Windows RDP 服务端并完成 TLS / NLA 认证（真实服务端联调）
    RdpConnect {
        /// 主机名或 IP
        host: String,
        /// 登录用户名
        #[arg(short, long)]
        user: String,
        /// RDP 端口
        #[arg(short, long, default_value_t = DEFAULT_RDP_PORT)]
        port: u16,
        /// Windows 域（可选）
        #[arg(short, long)]
        domain: Option<String>,
        /// 从该环境变量读取密码（不落盘、不出现在命令行历史）
        #[arg(long, default_value = "RDP_PASSWORD")]
        password_env: String,
        /// TLS 服务器证书 SHA-256 固定指纹（64 位十六进制，可逗号分隔）
        #[arg(long = "tls-cert-sha256", value_delimiter = ',')]
        tls_cert_sha256: Vec<String>,
        /// 仅使用 TLS 安全层（禁用 NLA / CredSSP）
        #[arg(long)]
        no_nla: bool,
        /// 收到指定数量图形更新后结束（0 = 仅连接与认证）
        #[arg(long, default_value_t = 0)]
        frames: u32,
        /// 连接/认证/读取总超时（秒）
        #[arg(long, default_value_t = 15)]
        timeout_secs: u64,
        /// 将最后一帧保存为 PPM(P6) 供目视核对
        #[arg(long)]
        dump_ppm: Option<PathBuf>,
        /// 将 RDPSND 解码后的 PCM 输出到平台音频设备（Windows WASAPI / Android AudioTrack）
        #[arg(long)]
        play_audio: bool,
    },
    /// 探测局域网标准 VNC（RFB 3.8）服务端版本与安全类型
    ProbeVnc {
        /// 主机名或 IP
        host: String,
        /// VNC 端口
        #[arg(short, long, default_value_t = DEFAULT_VNC_PORT)]
        port: u16,
    },
    /// 连接标准 VNC 服务端并完成认证/解码（真实服务端联调）
    VncConnect {
        /// 主机名或 IP
        host: String,
        /// VeNCrypt Plain / RSA-AES UserPass 用户名
        #[arg(short, long)]
        user: Option<String>,
        /// VNC 端口
        #[arg(short, long, default_value_t = DEFAULT_VNC_PORT)]
        port: u16,
        /// 从该环境变量读取密码（不落盘、不出现在命令行历史）
        #[arg(long, default_value = "VNC_PASSWORD")]
        password_env: String,
        /// 限制安全类型优先级（逗号分隔：vencrypt,ra2_256,ra2,ra2ne_256,ra2ne,vnc-auth,none）
        #[arg(long, value_delimiter = ',')]
        security: Vec<String>,
        /// VeNCrypt TLS 服务器证书 SHA-256 固定指纹（64 位十六进制，可逗号分隔）
        #[arg(long = "tls-cert-sha256", value_delimiter = ',')]
        tls_cert_sha256: Vec<String>,
        /// RSA-AES 服务端公钥 SHA-256 固定指纹（64 位十六进制，可逗号分隔）
        #[arg(long = "rsa-host-key-sha256", value_delimiter = ',')]
        rsa_host_key_sha256: Vec<String>,
        /// 收到指定数量 FramebufferUpdate 后结束（0 = 仅握手与认证）
        #[arg(long, default_value_t = 1)]
        frames: u32,
        /// 单步连接/握手/读取消息超时（秒）
        #[arg(long, default_value_t = 10)]
        timeout_secs: u64,
        /// 将最后一帧保存为 PPM(P6) 供目视核对
        #[arg(long)]
        dump_ppm: Option<PathBuf>,
    },
    /// 探测局域网 SSH 服务端 banner（RFC 4253）
    ProbeSsh {
        /// 主机名或 IP
        host: String,
        /// SSH 端口
        #[arg(short, long, default_value_t = DEFAULT_SSH_PORT)]
        port: u16,
    },
    /// 连接 SSH 服务端并完成认证/远程命令/本地端口转发（真实服务端联调）
    SshConnect {
        /// 主机名或 IP
        host: String,
        /// 登录用户名
        #[arg(short, long)]
        user: String,
        /// SSH 端口
        #[arg(short, long, default_value_t = DEFAULT_SSH_PORT)]
        port: u16,
        /// 私钥文件路径（提供时使用公钥认证，否则读取密码环境变量）
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// 从该环境变量读取密码（不落盘、不出现在命令行历史）
        #[arg(long, default_value = "SSH_PASSWORD")]
        password_env: String,
        /// 从该环境变量读取私钥口令（可选）
        #[arg(long)]
        key_passphrase_env: Option<String>,
        /// SSH 主机公钥 SHA-256 固定指纹（64 位十六进制，可逗号分隔）
        #[arg(long = "host-key-sha256", value_delimiter = ',')]
        host_key_sha256: Vec<String>,
        /// 连接后执行的远程命令（例如 "uname -a"）
        #[arg(long)]
        command: Option<String>,
        /// 本地转发规则 LOCAL_BIND=REMOTE_HOST:REMOTE_PORT（可重复）
        #[arg(long = "forward", value_delimiter = ',')]
        forward: Vec<String>,
        /// 连接/认证超时（秒）
        #[arg(long, default_value_t = 10)]
        timeout_secs: u64,
    },
    /// 通过 SSH 打开 SFTP 子系统并列出远端目录（真实服务端联调）
    SftpLs {
        /// 主机名或 IP
        host: String,
        /// 登录用户名
        #[arg(short, long)]
        user: String,
        /// SSH 端口
        #[arg(short, long, default_value_t = DEFAULT_SSH_PORT)]
        port: u16,
        /// 私钥文件路径（提供时使用公钥认证，否则读取密码环境变量）
        #[arg(long)]
        key_file: Option<PathBuf>,
        /// 从该环境变量读取密码（不落盘、不出现在命令行历史）
        #[arg(long, default_value = "SSH_PASSWORD")]
        password_env: String,
        /// 从该环境变量读取私钥口令（可选）
        #[arg(long)]
        key_passphrase_env: Option<String>,
        /// SSH 主机公钥 SHA-256 固定指纹（64 位十六进制，可逗号分隔）
        #[arg(long = "host-key-sha256", value_delimiter = ',')]
        host_key_sha256: Vec<String>,
        /// 远端目录路径
        #[arg(default_value = "/")]
        path: String,
        /// 连接/认证超时（秒）
        #[arg(long, default_value_t = 10)]
        timeout_secs: u64,
    },
    /// 启动自建 P2P 信令 + 中继服务端（TCP 与 UDP 监听同一端口）
    P2pServe {
        /// 监听地址（TCP 与 UDP 绑定同一端口）
        #[arg(long, default_value = "0.0.0.0:7000")]
        listen: SocketAddr,
        /// 等待双方打洞结果的最长时间（毫秒），超时自动回退中继
        #[arg(long, default_value_t = 2500)]
        punch_timeout_ms: u64,
    },
    /// 注册 P2P 房间，把主机本地 TCP 服务（如 RDP 127.0.0.1:3389）暴露给访客
    P2pHost {
        /// P2P 服务端地址 host:port（TCP/UDP 同端口）
        #[arg(long)]
        server: String,
        /// 房间号
        #[arg(long)]
        room: String,
        /// 从该环境变量读取房间令牌（不落盘、不出现在命令行历史）
        #[arg(long, default_value = "P2P_TOKEN")]
        token_env: String,
        /// 主机侧要暴露的本地 TCP 服务（如 127.0.0.1:3389）
        #[arg(long)]
        target: String,
        /// UDP 打洞窗口（毫秒）
        #[arg(long, default_value_t = 1500)]
        punch_window_ms: u64,
        /// 跳过 UDP 打洞直接走中继
        #[arg(long)]
        force_relay: bool,
    },
    /// 加入 P2P 房间并在本地监听端口，把连接转发到主机目标服务
    P2pConnect {
        /// P2P 服务端地址 host:port（TCP/UDP 同端口）
        #[arg(long)]
        server: String,
        /// 房间号
        #[arg(long)]
        room: String,
        /// 从该环境变量读取房间令牌（不落盘、不出现在命令行历史）
        #[arg(long, default_value = "P2P_TOKEN")]
        token_env: String,
        /// 本地监听地址（随后可用 rdp-connect/vnc-connect 连接此地址）
        #[arg(long, default_value = "127.0.0.1:13389")]
        listen: SocketAddr,
        /// UDP 打洞窗口（毫秒）
        #[arg(long, default_value_t = 1500)]
        punch_window_ms: u64,
        /// 跳过 UDP 打洞直接走中继
        #[arg(long)]
        force_relay: bool,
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

fn resolve_endpoint(raw: &str) -> anyhow::Result<SocketAddr> {
    let addrs: Vec<SocketAddr> = raw
        .to_socket_addrs()
        .with_context(|| format!("failed to resolve {raw}"))?
        .collect();
    addrs
        .iter()
        .find(|addr| addr.is_ipv4())
        .or_else(|| addrs.first())
        .copied()
        .with_context(|| format!("no socket address resolved for {raw}"))
}

fn parse_vnc_security_token(token: &str) -> anyhow::Result<VncSecurityType> {
    let normalized: String = token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    match normalized.as_str() {
        "vencrypt" => Ok(VncSecurityType::VeNCrypt),
        "rsaaes" | "ra2" => Ok(VncSecurityType::RsaAes),
        "rsaaesnoencrypt" | "ra2ne" => Ok(VncSecurityType::RsaAesNoEncrypt),
        "rsaaes256" | "ra2256" => Ok(VncSecurityType::RsaAes256),
        "rsaaes256noencrypt" | "ra2ne256" | "ra2256ne" => {
            Ok(VncSecurityType::RsaAes256NoEncrypt)
        }
        "vncauth" => Ok(VncSecurityType::VncAuth),
        "none" => Ok(VncSecurityType::None),
        _ => anyhow::bail!(
            "unsupported VNC security type '{token}', expected vencrypt|ra2_256|ra2|ra2ne_256|ra2ne|vnc-auth|none"
        ),
    }
}

fn parse_vnc_security_list(values: &[String]) -> anyhow::Result<Vec<VncSecurityType>> {
    let mut out = Vec::new();
    for value in values {
        for token in value.split(',') {
            let token = token.trim();
            if !token.is_empty() {
                out.push(parse_vnc_security_token(token)?);
            }
        }
    }
    if out.is_empty() {
        anyhow::bail!("--security requires at least one VNC security type");
    }
    Ok(out)
}

fn parse_sha256_values(values: &[String], label: &str) -> anyhow::Result<Vec<[u8; 32]>> {
    let mut out = Vec::new();
    for value in values {
        for raw in value.split(',') {
            let cleaned: String = raw
                .trim()
                .chars()
                .filter(|c| *c != ':' && *c != '-' && !c.is_whitespace())
                .collect();
            if cleaned.is_empty() {
                continue;
            }
            if cleaned.len() != 64 || !cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
                anyhow::bail!("{label} must be a 64-character hex SHA-256 fingerprint");
            }
            let mut digest = [0u8; 32];
            for (i, byte) in digest.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&cleaned[i * 2..i * 2 + 2], 16)
                    .with_context(|| format!("invalid hex in {label}"))?;
            }
            out.push(digest);
        }
    }
    Ok(out)
}

fn format_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

struct SshConnectionParams {
    host: String,
    user: String,
    port: u16,
    key_file: Option<PathBuf>,
    password_env: String,
    key_passphrase_env: Option<String>,
    host_key_sha256: Vec<String>,
    timeout_secs: u64,
}

async fn connect_ssh_client(params: SshConnectionParams) -> anyhow::Result<SshClient> {
    let addr = resolve_addr(&params.host, params.port)?;
    let auth = match params.key_file {
        Some(path) => {
            let passphrase = match params.key_passphrase_env {
                Some(env_name) => Some(
                    std::env::var(&env_name)
                        .with_context(|| format!("failed to read key passphrase env {env_name}"))?,
                ),
                None => None,
            };
            match passphrase {
                Some(passphrase) => SshAuth::public_key_file_with_passphrase(path, passphrase),
                None => SshAuth::public_key_file(path),
            }
        }
        None => {
            let password = std::env::var(&params.password_env).with_context(|| {
                format!(
                    "set {} to the SSH password (or pass --key-file)",
                    params.password_env
                )
            })?;
            SshAuth::password(password)
        }
    };
    let pins = parse_sha256_values(&params.host_key_sha256, "--host-key-sha256")?;
    let verify_host_key = move |key: &pr_ssh::SshServerKey| {
        let fingerprint = key.fingerprint_sha256_hex();
        if pins.is_empty() {
            return Err(CoreError::Auth(format!(
                "SSH host key {} ({}, OpenSSH {}); verify and retry with --host-key-sha256 {fingerprint}",
                fingerprint,
                key.algorithm(),
                key.openssh_fingerprint()
            )));
        }
        if pins.contains(&key.fingerprint_sha256()) {
            Ok(())
        } else {
            Err(CoreError::Auth(format!(
                "SSH host key fingerprint mismatch: {fingerprint}"
            )))
        }
    };
    let mut config = SshConfig::default_terminal(&params.host, &params.user);
    config.port = params.port;
    let timeout = Duration::from_secs(params.timeout_secs.max(1));
    info!(host = %params.host, %addr, user = %params.user, "connecting SSH server");
    let client = SshClient::connect_with_timeout(addr, config, auth, verify_host_key, timeout)
        .await
        .with_context(|| {
            format!(
                "SSH connect/auth failed for {}:{}",
                params.host, params.port
            )
        })?;
    let key = client.server_key();
    println!(
        "SSH Connect OK -> {}:{}, host_key={}, OpenSSH={}, SHA256={}",
        params.host,
        params.port,
        key.algorithm(),
        key.openssh_fingerprint(),
        key.fingerprint_sha256_hex()
    );
    Ok(client)
}

fn parse_forward_spec(spec: &str) -> anyhow::Result<TunnelSpec> {
    let (local_bind, remote) = spec.split_once('=').with_context(|| {
        format!("invalid --forward '{spec}', expected LOCAL_BIND=REMOTE_HOST:REMOTE_PORT")
    })?;
    let local_bind = local_bind.trim();
    let (remote_host, remote_port) = remote.trim().rsplit_once(':').with_context(|| {
        format!("invalid --forward remote '{remote}', expected REMOTE_HOST:REMOTE_PORT")
    })?;
    if local_bind.is_empty() || remote_host.is_empty() {
        anyhow::bail!("invalid --forward '{spec}', local bind and remote host must be non-empty");
    }
    let remote_port: u16 = remote_port
        .parse()
        .with_context(|| format!("invalid --forward remote port '{remote_port}'"))?;
    if remote_port == 0 {
        anyhow::bail!("invalid --forward '{spec}', remote port must be non-zero");
    }
    Ok(TunnelSpec {
        local_bind: local_bind.to_string(),
        remote_host: remote_host.to_string(),
        remote_port,
    })
}

fn save_ppm(path: &Path, fb: &Framebuffer) -> anyhow::Result<()> {
    let (width, height) = (fb.width(), fb.height());
    let mut out = Vec::with_capacity(32 + width as usize * height as usize * 3);
    out.extend_from_slice(format!("P6\n{width} {height}\n255\n").as_bytes());
    for pixel in fb.as_bytes().chunks_exact(4) {
        out.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(path, out).with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
}

fn save_rgba_ppm(path: &Path, width: u16, height: u16, rgba: &[u8]) -> anyhow::Result<()> {
    let expected = usize::from(width) * usize::from(height) * 4;
    if rgba.len() < expected {
        anyhow::bail!(
            "framebuffer too small: {} bytes, expected {expected} for {width}x{height} RGBA",
            rgba.len()
        );
    }
    let mut out = Vec::with_capacity(32 + usize::from(width) * usize::from(height) * 3);
    out.extend_from_slice(format!("P6\n{width} {height}\n255\n").as_bytes());
    for pixel in rgba[..expected].chunks_exact(4) {
        out.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(path, out).with_context(|| format!("failed to write {}", path.display()))?;
    Ok(())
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
        Commands::RdpConnect {
            host,
            user,
            port,
            domain,
            password_env,
            tls_cert_sha256,
            no_nla,
            frames,
            timeout_secs,
            dump_ppm,
            play_audio,
        } => {
            let password = std::env::var(&password_env)
                .with_context(|| format!("failed to read RDP password env {password_env}"))?;
            let pins = parse_sha256_values(&tls_cert_sha256, "--tls-cert-sha256")?;
            let mut cfg = RdpConfig::win11_default(&host, &user);
            cfg.port = port;
            cfg.domain = domain;
            cfg.enable_nla = !no_nla;
            cfg.tls_cert_sha256_pins = pins.iter().map(|pin| format_hex(pin)).collect();
            info!(
                %host,
                %port,
                %user,
                nla = cfg.enable_nla,
                frames,
                play_audio,
                "connecting RDP server"
            );
            let timeout = Duration::from_secs(timeout_secs.max(1));
            let mut session = RdpSession::new(cfg);
            let info = session
                .connect_with_timeout(&password, timeout)
                .await
                .with_context(|| {
                    format!(
                        "RDP connect/auth failed for {host}:{port} (set {password_env}; first run prints certificate SHA-256 for pinning)"
                    )
                })?;
            println!(
                "RDP Connect OK -> {host}:{port}, protocol={:?}, desktop={}x{}, io_channel={}, user_channel={}, kerberos={}",
                info.selected_protocol,
                info.desktop_width,
                info.desktop_height,
                info.io_channel_id,
                info.user_channel_id,
                info.kerberos_authenticated
            );
            println!("RDP TLS cert SHA-256: {}", info.tls_server_cert_sha256);
            println!(
                "RDP TLS cert SHA-1: {}, subject CN: {}",
                info.tls_server_certificate.sha1, info.tls_server_certificate.name
            );
            let play_only = play_audio && frames == 0;
            if frames == 0 && !play_audio {
                return Ok(());
            }
            let mut audio_sink: Option<Box<dyn AudioSink>> = if play_audio {
                let sink = open_default_sink()
                    .context("failed to open default platform audio output device")?;
                println!(
                    "RDP audio playback enabled -> backend={}",
                    platform_audio_backend()
                );
                Some(sink)
            } else {
                None
            };

            let mut received = 0u32;
            let mut audio_volume = AudioVolume::FULL;
            'frames: loop {
                let events = match tokio::time::timeout(timeout, session.next_events()).await {
                    Ok(result) => result?,
                    Err(_) if play_only => {
                        println!("RDP audio playback finished (no events for {timeout_secs}s)");
                        break 'frames;
                    }
                    Err(_) => anyhow::bail!(
                        "timed out after {timeout_secs}s waiting for RDP session event"
                    ),
                };
                for event in events {
                    match event {
                        RdpSessionEvent::GraphicsUpdate { region } => {
                            received += 1;
                            if frames > 0 {
                                println!(
                                    "Frame {received}/{frames}: region=({}, {}) {}x{}",
                                    region.left,
                                    region.top,
                                    region.width(),
                                    region.height()
                                );
                            }
                            if frames > 0 && received >= frames {
                                if let Some(path) = &dump_ppm {
                                    let (width, height) = session
                                        .framebuffer_dimensions()
                                        .context("RDP framebuffer unavailable")?;
                                    let fb = session
                                        .framebuffer()
                                        .context("RDP framebuffer unavailable")?;
                                    save_rgba_ppm(path, width, height, fb)?;
                                    println!("Saved last frame -> {}", path.display());
                                }
                                break 'frames;
                            }
                        }
                        RdpSessionEvent::Terminate(reason) => {
                            if play_only {
                                println!("RDP server terminated session: {reason}");
                                break 'frames;
                            }
                            anyhow::bail!(
                                "RDP server terminated session after {received}/{frames} frame(s): {reason}"
                            );
                        }
                        RdpSessionEvent::DesktopResized { width, height } => {
                            println!("RDP desktop resized to {width}x{height}")
                        }
                        RdpSessionEvent::LogonComplete => println!("RDP logon complete"),
                        RdpSessionEvent::LogonError { reason } => {
                            println!("RDP logon error: {reason:?}")
                        }
                        RdpSessionEvent::SessionId(id) => println!("RDP session id: {id}"),
                        RdpSessionEvent::ClipboardText { text } => {
                            println!(
                                "RDP clipboard text received: {} chars",
                                text.chars().count()
                            );
                        }
                        RdpSessionEvent::EgfxFrameComplete { frame_id } => {
                            println!("RDP EGFX frame complete: {frame_id}");
                        }
                        RdpSessionEvent::AudioPcm {
                            sample_rate,
                            channels,
                            timestamp,
                            pcm,
                        } => {
                            println!(
                                "RDP audio PCM: {sample_rate}Hz {channels}ch {} samples ts={timestamp}",
                                pcm.len()
                            );
                            if let Some(sink) = audio_sink.as_mut() {
                                let mut samples = pcm;
                                audio_volume.apply_to(&mut samples, channels);
                                sink.write_frame(&AudioFrame {
                                    sample_rate,
                                    channels,
                                    timestamp_us: u64::from(timestamp),
                                    samples,
                                })
                                .with_context(|| {
                                    format!(
                                        "failed to play RDP audio ({sample_rate}Hz {channels}ch)"
                                    )
                                })?;
                            }
                        }
                        RdpSessionEvent::AudioVolume { left, right } => {
                            audio_volume = AudioVolume::new(left, right);
                            println!("RDP audio volume: left={left} right={right}");
                        }
                        RdpSessionEvent::AudioPitch { pitch } => {
                            println!("RDP audio pitch: {pitch}");
                        }
                        RdpSessionEvent::AudioClose => {
                            println!("RDP audio closed");
                            if let Some(sink) = audio_sink.as_mut() {
                                sink.flush().context("failed to flush RDP audio output")?;
                            }
                        }
                        RdpSessionEvent::PointerDefault
                        | RdpSessionEvent::PointerHidden
                        | RdpSessionEvent::PointerPosition { .. }
                        | RdpSessionEvent::PointerBitmap { .. } => {}
                    }
                }
            }
        }
        Commands::ProbeVnc { host, port } => {
            let addr = resolve_addr(&host, port)?;
            info!(%host, %addr, "probing VNC RFB 3.8 handshake");
            let mut stream = connect_tcp_with_timeout(addr, Duration::from_secs(5)).await?;
            let cfg = VncConfig::lan_default(&host);
            let sec = negotiate_rfb_3_8(&mut stream, &cfg.preferred_security).await?;
            println!("VNC Probe OK -> {host}:{port}, selected_security={sec:?}");
        }
        Commands::VncConnect {
            host,
            user,
            port,
            password_env,
            security,
            tls_cert_sha256,
            rsa_host_key_sha256,
            frames,
            timeout_secs,
            dump_ppm,
        } => {
            let addr = resolve_addr(&host, port)?;
            let mut cfg = VncConfig::lan_default(&host);
            cfg.port = port;
            if !security.is_empty() {
                cfg.preferred_security = parse_vnc_security_list(&security)?;
            }
            let password = match std::env::var(&password_env) {
                Ok(value) => Some(value),
                Err(std::env::VarError::NotPresent) => None,
                Err(err) => anyhow::bail!("failed to read password env {password_env}: {err}"),
            };
            let credentials = password.map(|p| VncCredentials::new(user.unwrap_or_default(), p));
            let tls_pins = parse_sha256_values(&tls_cert_sha256, "--tls-cert-sha256")?;
            let tls = if tls_pins.is_empty() {
                VncTlsConfig::system_roots()
            } else {
                VncTlsConfig::pinned_sha256(tls_pins)
            };
            let auth = VncAuthConfig { credentials, tls };
            let rsa_pins = parse_sha256_values(&rsa_host_key_sha256, "--rsa-host-key-sha256")?;
            let verify_rsa_host_key = move |key: &RsaAesServerKey| {
                let fingerprint = key.fingerprint_sha256();
                if rsa_pins.is_empty() {
                    return Err(CoreError::Auth(format!(
                        "RSA-AES host key fingerprint {} (RealVNC display: {}); verify and retry with --rsa-host-key-sha256 {}",
                        key.fingerprint_sha256_hex(),
                        key.realvnc_fingerprint(),
                        key.fingerprint_sha256_hex()
                    )));
                }
                if rsa_pins.contains(&fingerprint) {
                    Ok(())
                } else {
                    Err(CoreError::Auth(format!(
                        "RSA-AES host key fingerprint mismatch: {}",
                        key.fingerprint_sha256_hex()
                    )))
                }
            };

            let timeout = Duration::from_secs(timeout_secs.max(1));
            info!(%host, %addr, security = ?cfg.preferred_security, frames, "connecting VNC server");
            let mut client = VncTcpClient::connect_with_timeout(
                addr,
                cfg,
                &auth,
                verify_rsa_host_key,
                timeout,
            )
            .await
            .with_context(|| {
                format!(
                    "VNC connect/auth failed for {host}:{port} (set {password_env} for password auth)"
                )
            })?;
            let init = client.server_init().clone();
            println!(
                "VNC Connect OK -> {host}:{port}, security={:?}, encrypted={}, desktop=\"{}\" {}x{}",
                client.security_type(),
                client.is_encrypted(),
                init.name,
                init.width,
                init.height
            );
            if let Some(cert_fp) = client.peer_certificate_sha256() {
                println!("VeNCrypt TLS cert SHA-256: {}", format_hex(&cert_fp));
            }
            if frames == 0 {
                client.close().await?;
                return Ok(());
            }

            let mut received = 0u32;
            while received < frames {
                let message = tokio::time::timeout(timeout, client.read_server_message())
                    .await
                    .with_context(|| {
                        format!("timed out after {timeout_secs}s waiting for VNC server message")
                    })??;
                match message {
                    Some(VncEvent::FramebufferUpdated { rectangles }) => {
                        received += 1;
                        let (width, height) = {
                            let fb = client.framebuffer();
                            (fb.width(), fb.height())
                        };
                        println!(
                            "Frame {received}/{frames}: {width}x{height}, rectangles={}",
                            rectangles.len()
                        );
                        if received < frames {
                            let resized = rectangles
                                .iter()
                                .any(|r| r.encoding == VncEncoding::DesktopSize as i32);
                            client.request_framebuffer_update(!resized).await?;
                        } else if let Some(path) = &dump_ppm {
                            save_ppm(path, client.framebuffer())?;
                            println!("Saved last frame -> {}", path.display());
                        }
                    }
                    Some(VncEvent::Bell) => println!("Bell"),
                    Some(VncEvent::ClipboardText(text)) => {
                        println!("Clipboard: {text}");
                    }
                    None => anyhow::bail!(
                        "VNC server closed connection after {received}/{frames} frame(s)"
                    ),
                }
            }
            client.close().await?;
        }
        Commands::ProbeSsh { host, port } => {
            let addr = resolve_addr(&host, port)?;
            info!(%host, %addr, "probing SSH server banner");
            let mut stream = connect_tcp_with_timeout(addr, Duration::from_secs(5)).await?;
            let banner = read_ssh_banner(&mut stream).await?;
            println!("SSH Probe OK -> {host}:{port}, banner={banner}");
        }
        Commands::SshConnect {
            host,
            user,
            port,
            key_file,
            password_env,
            key_passphrase_env,
            host_key_sha256,
            command,
            forward,
            timeout_secs,
        } => {
            let client = connect_ssh_client(SshConnectionParams {
                host: host.clone(),
                user,
                port,
                key_file,
                password_env,
                key_passphrase_env,
                host_key_sha256,
                timeout_secs,
            })
            .await?;
            if let Some(command) = command {
                let output = client.run_command(&command).await?;
                print!("{}", String::from_utf8_lossy(&output.stdout));
                eprint!("{}", String::from_utf8_lossy(&output.stderr));
                println!("exit_status={:?}", output.exit_status);
                if output.exit_status != Some(0) {
                    client.disconnect().await?;
                    anyhow::bail!("SSH command exited with status {:?}", output.exit_status);
                }
            }
            if !forward.is_empty() {
                let mut tunnels = Vec::new();
                for spec in &forward {
                    let tunnel = parse_forward_spec(spec)?;
                    let server = client.serve_local_forward(&tunnel).await?;
                    println!(
                        "SSH forward ready -> {} => {}:{}",
                        server.local_addr(),
                        tunnel.remote_host,
                        tunnel.remote_port
                    );
                    tunnels.push(server);
                }
                println!("Press Ctrl+C to close SSH forwarding tunnels.");
                tokio::signal::ctrl_c().await?;
                for server in tunnels {
                    server.close().await;
                }
            }
            client.disconnect().await?;
        }
        Commands::SftpLs {
            host,
            user,
            port,
            key_file,
            password_env,
            key_passphrase_env,
            host_key_sha256,
            path,
            timeout_secs,
        } => {
            let client = connect_ssh_client(SshConnectionParams {
                host: host.clone(),
                user,
                port,
                key_file,
                password_env,
                key_passphrase_env,
                host_key_sha256,
                timeout_secs,
            })
            .await?;
            let mut sftp = client
                .open_sftp()
                .await
                .with_context(|| format!("failed to open SFTP subsystem on {host}:{port}"))?;
            let canonical = sftp.canonicalize(&path).await?;
            let mut entries = sftp.list_dir(&canonical).await?;
            entries.sort_by(|a, b| a.name.cmp(&b.name));
            println!(
                "SFTP List OK -> {host}:{port} {}, entries={}",
                canonical,
                entries.len()
            );
            for entry in entries {
                let kind = if entry.is_dir { "d" } else { "-" };
                println!("{kind}\t{}\t{}", entry.size_bytes, entry.name);
            }
            sftp.close().await?;
            client.disconnect().await?;
        }
        Commands::P2pServe {
            listen,
            punch_timeout_ms,
        } => {
            let config = P2pServerConfig {
                punch_timeout: Duration::from_millis(punch_timeout_ms.max(100)),
            };
            let server = P2pServer::bind(listen, config).await?;
            let addr = server.local_addr()?;
            println!("P2P rendezvous+relay server listening on {addr} (TCP + UDP)");
            info!(%addr, "P2P server started");
            server.run().await?;
        }
        Commands::P2pHost {
            server,
            room,
            token_env,
            target,
            punch_window_ms,
            force_relay,
        } => {
            let token = std::env::var(&token_env)
                .with_context(|| format!("failed to read P2P room token env {token_env}"))?;
            let server_addr = resolve_endpoint(&server)?;
            let target_addr = resolve_endpoint(&target)?;
            let mut cfg = HostConfig::new(server_addr, room.clone(), token, target_addr);
            cfg.punch_window = Duration::from_millis(punch_window_ms.max(10));
            cfg.force_relay = force_relay;
            println!(
                "P2P host: room='{room}' target={target_addr} server={server_addr}; waiting for guests (Ctrl+C to stop)"
            );
            loop {
                match connect_host(&cfg).await {
                    Ok(established) => {
                        println!(
                            "P2P paired with guest: path={} peer={:?}",
                            established.path, established.peer_addr
                        );
                        if let Err(err) = run_host_tunnel(established.transport, target_addr).await
                        {
                            eprintln!("P2P tunnel ended with error: {err}");
                        } else {
                            println!("P2P tunnel closed by guest; waiting for next guest...");
                        }
                    }
                    Err(err) => eprintln!("P2P host connect failed: {err}"),
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
        Commands::P2pConnect {
            server,
            room,
            token_env,
            listen,
            punch_window_ms,
            force_relay,
        } => {
            let token = std::env::var(&token_env)
                .with_context(|| format!("failed to read P2P room token env {token_env}"))?;
            let server_addr = resolve_endpoint(&server)?;
            let listener = tokio::net::TcpListener::bind(listen)
                .await
                .with_context(|| format!("failed to bind local tunnel listener {listen}"))?;
            let local_addr = listener.local_addr()?;
            let mut cfg = GuestConfig::new(server_addr, room.clone(), token);
            cfg.punch_window = Duration::from_millis(punch_window_ms.max(10));
            cfg.force_relay = force_relay;
            println!("P2P guest: room='{room}' server={server_addr}; requesting tunnel...");
            let established = connect_guest(&cfg).await?;
            println!(
                "P2P tunnel ready: path={} peer={:?} local={local_addr}",
                established.path, established.peer_addr
            );
            println!("Forwarding {local_addr} -> room '{room}' target via server (Ctrl+C to stop)");
            run_guest_tunnel(established.transport, listener).await?;
            println!("P2P tunnel closed.");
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
