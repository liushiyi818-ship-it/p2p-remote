# Windows & Android 交接与联调清单

> 本仓库分工：**我们负责共享 Rust 内核 + Windows & Android 客户端（`apps/flutter`）**；macOS / iOS 由协作团队在 `apps/apple/` 对接 `crates/pr-ffi`。

## 1. 本地验证命令（Linux / Windows）

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

当前离线验证基线：**162 / 162** Rust 单元测试与集成测试通过；另有 2 个需真实服务端的 `#[ignore]` 联调测试（VNC 与 SSH，见下）。

真实服务端联调测试命令：
```bash
# 真实 VNC（密码从环境变量读取）
PRDESK_VNC_HOST=... PRDESK_VNC_PASSWORD=... cargo test -p pr-vnc --test live_vnc -- --ignored --nocapture

# 真实 SSH（密码或私钥文件 + 主机公钥 SHA-256 固定；设置 PRDESK_SSH_SFTP_PATH 可附带 SFTP 列目录）
PRDESK_SSH_HOST=... PRDESK_SSH_USER=... PRDESK_SSH_PASSWORD=... PRDESK_SSH_HOST_KEY_SHA256=<64hex> \
  cargo test -p pr-ssh --test live_ssh -- --ignored --nocapture
```

## 2. 局域网多协议探测（`prdesk`）

```bash
# mDNS 局域网发现（_rfb._tcp / _rdp._tcp）
cargo run -p prdesk -- list

# Apple 屏幕共享握手探测（默认强制 H.264 4:2:0 / payload 123）
cargo run -p prdesk -- connect <mac-ip-or-host> -u <username> --h264-only

# Windows RDP X.224 安全协商探测
cargo run -p prdesk -- probe-rdp <win-ip-or-host> -u <username>

# Windows RDP 真实服务端 TLS/NLA 认证联调（密码从环境变量读取，不落盘）
# 首次不带 --tls-cert-sha256 会因证书校验失败打印服务器叶子证书 SHA-256，核对后带指纹重连
# 仅用纯 TLS（禁用 NLA / CredSSP）时加 --no-nla
# --frames N 收到 N 个图形更新后退出（0 = 仅连接与认证），--dump-ppm 将最后一帧存为 P6 供目视核对
RDP_PASSWORD=... cargo run -p prdesk -- rdp-connect <win-ip-or-host> -u <username> \
  [--domain <domain>] [--tls-cert-sha256 <64hex>] [--no-nla] [--timeout-secs 15] [--frames 1] [--dump-ppm frame.ppm]

# 标准 VNC（RFB 3.8）握手探测
cargo run -p prdesk -- probe-vnc <vnc-ip-or-host>

# 标准 VNC 真实服务端认证/解码联调（密码从环境变量读取，不落盘）
# 例：VNC_PASSWORD=... cargo run -p prdesk -- vnc-connect 192.168.1.20 --security vnc-auth --frames 1 --dump-ppm frame.ppm
# VeNCrypt TLS 需加 --tls-cert-sha256 <sha256>；RSA-AES 首次运行会打印主机公钥指纹，核对后用 --rsa-host-key-sha256 <sha256> 重连
cargo run -p prdesk -- vnc-connect <vnc-ip-or-host> [--user <name>] [--security vencrypt,ra2_256,vnc-auth,none] [--frames 1] [--dump-ppm frame.ppm]

# SSH 服务端 banner 探测（RFC 4253）
cargo run -p prdesk -- probe-ssh <ssh-ip-or-host>

# SSH 真实服务端认证/远程命令/本地端口转发联调（密码通过环境变量读取，不落盘）
# 首次不带 --host-key-sha256 会打印主机公钥 SHA-256 并拒绝连接，核对后再带指纹重连
# 转发示例：--forward 127.0.0.1:15900=127.0.0.1:5900 将远端 VNC 映射到本地
SSH_PASSWORD=... cargo run -p prdesk -- ssh-connect <ssh-ip-or-host> -u <username> \
  --host-key-sha256 <64hex> --command "uname -a" [--forward 127.0.0.1:15900=127.0.0.1:5900]
# 公钥认证：--key-file <path> [--key-passphrase-env <ENV>]

# SSH SFTP 目录列举联调（同样支持密码环境变量 / --key-file / --host-key-sha256）
SSH_PASSWORD=... cargo run -p prdesk -- sftp-ls <ssh-ip-or-host> -u <username> \
  --host-key-sha256 <64hex> /home/<username>

# 如需抓包对照解密记录层（核实 0x1c / 0x1d / 0x450–0x456 线缆字节序）
cargo run -p pr-pcap -- capture.pcap --port 5900 --key-hex <32hex> --iv-hex <32hex>
```

## 2.1 自建 P2P 远程通道（`prdesk p2p-*`）

`crates/pr-p2p` 提供不依赖第三方服务的 P2P 隧道：单端口（TCP+UDP）信令与中继、双端 HMAC 房间令牌互验（服务端不保存明文令牌）、UDP 打洞直连（可靠有序消息通道，4 秒保活与 20 秒对端静默超时、关闭通知）与 TCP 中继自动回退、多流 TCP 隧道（支持 TCP 半关闭、目标连接 5 秒超时）。本机 CLI 实测直连路径并在停掉服务端后仍能正常收发。

```bash
# 服务端（云主机或局域网机器；放行 TCP+UDP 7000）
cargo run -p prdesk -- p2p-serve --listen 0.0.0.0:7000

# 被控端（如 Windows 主机，暴露本机 RDP 3389；VNC 用 5900，SSH 用 22）
P2P_TOKEN=... cargo run -p prdesk -- p2p-host \
  --server <server-ip>:7000 --room demo --target 127.0.0.1:3389

# 控制端（本地 127.0.0.1:13389 经 P2P 隧道转发到被控端目标服务）
P2P_TOKEN=... cargo run -p prdesk -- p2p-connect \
  --server <server-ip>:7000 --room demo --listen 127.0.0.1:13389

# 连接本地转发端口进行端到端验证
RDP_PASSWORD=... cargo run -p prdesk -- rdp-connect 127.0.0.1 --port 13389 -u <username>
```

说明：
- 两端先尝试 UDP 打洞直连；若防火墙限制 UDP 或打洞超时，自动回退经服务端 TCP 中继。可在两端都加 `--force-relay` 跳过打洞强制中继。
- 房间令牌只从环境变量读取（默认 `P2P_TOKEN`，可用 `--token-env` 修改），不落盘、不出现在命令行历史。
- 当前本机缺少 Flutter / Android SDK / NDK，Android APK 尚无法构建；`pr-p2p` 为纯 Rust 实现，已通过 `pr-ffi` 导出 `start_p2p_host(FfiP2pHostConfig)` / `start_p2p_guest(FfiP2pGuestConfig)` / `FfiP2pTunnel::{state, stop}` 及 JSON 转换辅助函数供 Windows/Android 客户端接入（`FfiP2pTunnelState` 提供路径、对端地址与本地监听地址），后续在 Flutter 客户端补齐调用。Flutter `PrFfiBridge` 已新增 `P2pHostConfig`/`P2pGuestConfig`/`P2pTunnelState`/`P2pTunnelHandle` 契约与 `MockPrFfiBridge` 的 `startP2pHost`/`startP2pGuest` 实现及 Dart 单测；设备库右上角已接入 `P2pPage`（控制端/被控端配置、隧道状态展示、控制端一键打开本地转发端口的远程会话），当前环境无 Flutter/Dart 工具链，尚未执行 `flutter test`。

## 3. 补齐 Windows & Android Flutter 原生工程

在安装了 Flutter SDK（Windows 需 Visual Studio C++ 工作负载；Android 需 NDK）的机器上：

```bash
cd apps/flutter
flutter create --platforms=windows,android .
flutter pub get
flutter test
```

随后按以下顺序接入原生能力：
- **FFI 绑定**：依据已就绪的 `apps/flutter/flutter_rust_bridge.yaml` 运行 `flutter_rust_bridge_codegen generate`，替换 `apps/flutter/lib/src/bridge/pr_ffi_api.dart` 中的 `MockPrFfiBridge`（对接 `discover_lan_devices`、`SessionManager`、`encode_input_for_protocol`、`verify_host_key_tofu`）。
- **Windows**：将 `crates/pr-decode/src/windows.rs` 接到 D3D11VA / MediaFoundation 或 FFmpeg，经 `TextureRegistrar` 注册共享纹理句柄（`ExternalTextureHandle::D3d11SharedHandle`）。
- **Android**：将 `crates/pr-decode/src/android.rs` 经 JNI 接到 `MediaCodec`（默认 H.264 4:2:0 / payload 123），直出 `SurfaceTexture`（`ExternalTextureHandle::AndroidSurfaceTexture`）。
- **音频输出**：`crates/pr-media` 已实现 Windows WASAPI（`WasapiSink`，共享模式 `AUTOCONVERTPCM | SRC_DEFAULT_QUALITY`，格式变化自动重建流）与 Android `AudioTrack`（`AudioTrackSink`，手写 JNI C ABI）。Flutter 事件循环收到 `RdpSessionEvent::AudioPcm`/`AudioVolume`/`AudioClose` 时调用 `pr_ffi::FfiAudioPlayer::{write_pcm,set_volume,flush}`；Android 需先在任意 Java native 方法中调用 `prdesk_android_bind_jni_env(JNIEnv*)` 注册 `JavaVM*`，否则 `open_default_sink()` 返回 `Unimplemented`。CLI 可用 `prdesk rdp-connect ... --play-audio` 直接验证。

## 4. 模块接入进度（M2）
- [x] `crates/pr-discovery`：已接入纯 Rust `mdns-sd` 0.23（`Apache-2.0 OR MIT`）
- [x] `crates/pr-rdp`：已接入 `ironrdp` 0.18 真实 TPKT/X.224 `ConnectionRequest` / `ConnectionConfirm` 编解码与协商流程，并实现真实 `RdpSession::connect` / `connect_with_timeout`（TCP → X.224 → `ironrdp-tls` 0.3 `rustls-ring` TLS 升级 → 可选 NLA/CredSSP（NTLM，CredSSP 交互期间拒绝 KDC/Kerberos 网络请求）→ 能力交换与连接激活）；TLS 支持系统根证书+域名严格校验（失败时提示服务器叶子证书 SHA-256 以便 TOFU 固定），或通过 `tls_cert_sha256_pins` 固定指纹且未通过前不发送任何 RDP 数据/凭据；`connect` 返回 `RdpConnectionInfo`（安全协议、桌面尺寸、通道 ID、TLS 证书指纹）；凭据仅由调用方传入不落盘。并接入 `ironrdp-session` 活跃阶段：连接成功后创建 `ActiveStage` 与 `RgbA32` 帧缓冲，`RdpSession::next_events` 持续处理服务端 PDU 并输出 `RdpSessionEvent`（图形更新区域、指针默认/隐藏/位置/位图、登录完成、会话 ID、剪贴板文本、EGFX 帧完成 `EgfxFrameComplete`、桌面尺寸变更（自动重激活完成）、终止），`framebuffer`/`framebuffer_dimensions` 暴露当前帧缓冲；启用 ironrdp `dvc`/`displaycontrol` features 并接入 `ironrdp-egfx` 0.5：连接时挂载 `DrdynvcClient` + `DisplayControlClient` + `GraphicsPipelineClient`（`RdpConfig::enable_egfx_h264` 同时设置 `SUPPORT_DYN_VC_GFX_PROTOCOL`），默认不内置软件 H.264 解码器因此仅宣告 V8 能力并走非 AVC 表面更新软件解码/合成（`egfx_active`/`egfx_total_frames_decoded` 查询状态），可通过 `RdpSession::with_egfx_h264_decoder_factory` 注入每表面一个的 `H264Decoder` 工厂以启用 AVC420/AVC444，`poll_egfx_decoder` 供异步解码器驱动回填帧缓冲，`RdpSession::resize` 经 MS-RDPEDISP 发送单主屏布局请求（要求 Display Control 通道就绪），收到 `DeactivateAll` 时用保存的 `ConnectionActivationFactory` 自动驱动 Deactivation-Reactivation 序列、调用 `ActiveStage::reactivate` 并按新桌面尺寸重建帧缓冲、更新 `RdpConnectionInfo` 与 `RdpConfig`；`send_input`/`release_all_input` 经 `ironrdp-input` 映射 `InputEvent`（指针移动/按键/滚轮、X11 keysyms 与 ASCII 到 PC set-1 扫描码、Unicode/原始 keycode）并通过 fast-path 输入发送。并接入 `ironrdp` CLIPRDR 文本剪贴板（`RdpConfig::enable_clipboard` 挂载 `CliprdrClient` 与共享后端，支持 `set_local_clipboard_text` 广播 `CF_UNICODETEXT` 格式列表并在 Ready 后响应服务端 `FormatDataRequest`，`next_events` 输出 `RdpSessionEvent::ClipboardText` 并自动请求服务端文本；并接入 `ironrdp` `rdpsnd` feature 音频输出（`RdpConfig::enable_audio` 同时挂载静态 `Rdpsnd` 与 `DrdynvcClient` 的 `AUDIO_PLAYBACK_DVC` / `AUDIO_PLAYBACK_LOSSY_DVC`，宣告 16-bit PCM 48k/44.1k 立体声与单声道格式，经 `AudioDecoder` 将 PCM/G.711/ADPCM/GSM 6.10 解码为交织 i16 PCM，`next_events` 输出 `RdpSessionEvent::{AudioPcm,AudioVolume,AudioPitch,AudioClose}`，`audio_format`/`audio_decoded_chunks` 查询状态，音量/音调/关闭以事件通知平台层）；配套进程内 `ironrdp-server` 回环集成测试（指纹固定 TLS 成功、指纹不匹配拒绝、严格校验拒绝自签名并提示指纹、混合 NLA 成功、错误密码拒绝、位图更新写入帧缓冲、指针/按键/滚轮回环输入转发、双向 Unicode 文本剪贴板交换、DISP 分辨率请求转发到服务端显示回调、服务端 Resize 触发自动重激活且新尺寸帧缓冲/图形更新/输入转发可用、EGFX V8 未压缩表面区域合成与增量区域事件/帧确认、注入 `H264Decoder` 工厂后协商 AVC420 帧解码写入帧缓冲、RDPSND 静态通道与动态 AUDIO_PLAYBACK_DVC 格式协商/PCM 解码/WaveConfirm/音量/关闭回环）；并按 Ferry `RDPClient` 补齐 Windows 被控场景能力：`RdpConfig::enable_rdpei`（默认开启，挂载 `RdpeiClient` V300/10 触点）与 `rdpei_state`/`send_touch_event`/`send_pen_event`（多点触摸状态机、笔压力/倾斜/旋转、重述未变化接触、`release_all_input` 自动取消接触）；`RdpConnectionInfo::tls_server_certificate`（叶子证书 SHA-256/SHA-1/主题 CN，最简 ASN.1 DER 解析，严格校验失败文案同时提示三种信息）；`with_progress_callback`/`current_progress` 上报 `RdpConnectProgress::{Login{nla},Session,Resizable,Logon}`；`last_end_reason` 结构化结束原因（Closed/Transport/Timeout/Tls/Login/Negotiation/NlaRequired/TlsIncompatible/Rejected/Expired/NoRights/TakenOver/AccountRestricted/LockedOut/ProtocolError/Other）与 `RdpSessionEvent::LogonError`（服务端登录错误 NTSTATUS 映射）；回环测试覆盖触摸/笔编码、进度顺序、EOF/协商失败/超时结束原因与证书身份（待补：富文本与文件剪贴板、FFI/Flutter 接线）、`prdesk rdp-connect` 联调命令（支持 `--frames`/`--dump-ppm`/`--play-audio`）；已接入平台音频输出后端（Windows WASAPI 本机单测已实际播放；Android AudioTrack 通过假 JNI 函数表单测验证 JNI 槽位与调用约定，待实机联调）；待补真实 Windows 11 实机验证（含 Windows/Android 平台 H.264 硬解接入与 EGFX 实机验证、RDPSND/DVC 音频实机验证）、Android AudioTrack 实机联调与 Flutter `FfiAudioPlayer` 事件循环接线、剪贴板文件/非文本格式与慢速路径输入
- [x] `crates/pr-ssh`：已接入 `russh` 0.66（`ring` 后端，`Apache-2.0`）、隧道/PTY 管理与 RFC 4253 banner 读取，并实现真实 `SshClient`（`check_server_key` 主机公钥 SHA-256 固定回调、`None`/密码/私钥文件认证、远程命令执行、PTY+Shell 交互读写与窗口调整、`direct-tcpip` 本地端口转发 `serve_local_forward`、连接/认证总超时）与 SFTP v3 客户端 `SftpClient`（`SshClient::open_sftp` 启动 `sftp` 子系统并完成 INIT/VERSION 协商，支持 `canonicalize`/`stat`/`list_dir`/`read_file`/`write_file`/`create_dir`/`remove_file`/`remove_dir`，含包长校验与错误码映射），配套进程内 `russh::server` 回环集成测试（含虚拟 SFTP 服务端）、`prdesk ssh-connect`/`prdesk sftp-ls` 联调命令与 `crates/pr-ssh/tests/live_ssh.rs` 环境变量驱动 live 测试（可选 `PRDESK_SSH_SFTP_PATH`）；待补真实 SSH 服务端实机验证记录与 Flutter UI 接线
- [x] `crates/pr-vnc`：已实现 RFB 3.8 握手、常用消息编解码、`Framebuffer`（`Raw`/`CopyRect`/`DesktopSize`）、`Tight` 控制字节/紧凑长度/密钥位序规整、`TpixelCodec` 按协商 `PixelFormat` 解析 TPIXEL（32bpp depth-24 8-bit 紧凑 3 字节 `[R,G,B]`，其余真彩格式回落完整 `PIXEL`）、`TightDecoderState` 4 条持久化 zlib 流驱动的 `Tight Fill` 与 `Tight Basic`（Copy/调色板/Gradient，控制字节 reset 掩码对所有子编码生效）、`Tight JPEG` 子编码（`jpeg-decoder` 0.3 纯 Rust 解码并校验尺寸，默认编码列表声明 JPEG Quality Level 伪编码 -23），以及 `ZrleDecoderState`（持久 zlib 流、按协商像素格式解析 CPIXEL、64×64 tile 的 Raw/Solid/Packed Palette/Plain RLE/Palette RLE，`VncDecoderState` 统一复用），以及 `vencrypt` 模块的 VeNCrypt 0.2 版本/子类型协商、`rustls` 0.23（`ring` 后端）TLS 升级（支持系统根证书或服务器叶子证书 SHA-256 指纹固定/TOFU）、`X509Vnc`/`X509Plain`/`X509None` 与 `Plain` 子类型认证（VNC auth DES-ECB、Plain 凭据负载）、`SecurityResult` 及 `VncTransport`（`Plain`/`Tls`）统一读写；以及 `VncSession::handshake_vnc_auth` 独立 VNC auth 握手（DES-ECB 挑战响应）、`rsa_aes` 模块的 RSA-AES 安全类型（RA2/RA2ne/RA2_256/RA2ne_256，RSA PKCS#1 v1.5 密钥与随机数交换、SHA-1/SHA-256 派生 AES-128/256-EAX 分帧流、公钥哈希确认、UserPass/Pass 凭据传输、主机公钥 SHA-1/RealVNC 展示指纹与 SHA-256 指纹回调校验，RA2ne 认证后恢复明文传输）；匿名 TLS 子类型（257–259）因 rustls 不支持而返回 `Unimplemented`；以及 `VncSession` 解码器消息循环（`VncEvent::{FramebufferUpdated,Bell,ClipboardText}`、`read_server_message` 分发并丢弃 `SetColourMapEntries`、每次 `FramebufferUpdate` 后发送增量请求且 `DesktopSize` 后改为非增量新尺寸请求、`connect` 持续循环至服务端 EOF）；以及 `VncClient`/`VncTcpClient` TCP 认证驱动（`handshake` 自动按服务端选择分发 `None`/`VncAuth`/`VeNCrypt`/RSA-AES 认证、统一 `VncClientTransport` 读写与加密/证书指纹查询、`connect`/`connect_with_timeout` 覆盖连接+认证总超时、输入事件/剪贴板/增量刷新请求与 `run` 解码循环、RSA 主机公钥回调在发送客户端密钥前校验、凭据仅来自调用方/环境变量），以及 `prdesk vnc-connect` 真机联调命令与 `crates/pr-vnc/tests/live_vnc.rs` 环境变量驱动 live 测试，待补真实服务端实机验证记录、凭据钥匙串/UI 与客户端调用接线
- [x] `crates/pr-p2p`：已实现自建 P2P 隧道（TCP/UDP 同端口信令、NAT 地址观测、UDP 打洞、可靠有序 UDP 消息通道、TCP 中继回退与一次性 relay token、多流 TCP 隧道），含 12 个单元测试与 5 个集成测试（直连且停服后仍可收发、强制中继回退、错误令牌拒绝、直连与中继多流并发及半关闭回显压测），并对数据面做了加固（Windows UDP 瞬态接收错误不再直接断开、保活/对端静默超时检测、关闭通知、瞬态发送校验、目标连接超时、服务端单连接单房间与握手超时）；已接入 `prdesk p2p-serve`/`p2p-host`/`p2p-connect` 完成本机 CLI 直连实测；已通过 `pr-ffi` 导出主机/访客隧道启动与句柄契约（令牌 `Debug` 脱敏，新增 4 个 FFI 集成测试）；Flutter `PrFfiBridge` 已新增 P2P 契约与 Mock（待 Flutter 工具链执行 `flutter test`、真实 FFI 接线与真实 NAT 公网联调）
- [x] `apps/flutter`：已完成设备库（扫描/筛选/增删）、远程会话页（手势/粘性修饰键/分辨率切换）、P2P 远程连接页（控制端/被控端、本地转发会话入口）、SSH 终端页占位、客户端设置页、TOFU 主机指纹确认弹窗及基础测试文件
