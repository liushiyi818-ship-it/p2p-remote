# Windows & Android 交接与联调清单

> 本仓库分工：**我们负责共享 Rust 内核 + Android 控制端客户端（`apps/flutter`）**；Windows 仅作为零安装被控端（使用系统自带 RDP 服务），不开发/交付 Windows 客户端，`apps/flutter/windows/` 仅为本机测试载体；macOS / iOS 由协作团队在 `apps/apple/` 对接 `crates/pr-ffi`。
>
> **当前产品范围**：只做 **Windows（被控端）与 Android（控制端）** 之间的远程连接；Apple 屏幕共享、Apple 主机公钥 TOFU 探测及其相关待办标记为**非当前范围**。

## 1. 本地验证命令（Linux / Windows）

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

当前离线验证基线：**174 / 174** Rust 单元测试与集成测试通过；另有 2 个需真实服务端的 `#[ignore]` 联调测试（VNC 与 SSH，见下）。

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

# Apple 屏幕共享握手探测（内核保留能力，非当前产品范围）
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
- 本机已安装 Flutter 3.50.3/Dart 3.14.3（Android SDK/NDK 仍缺失，Android 控制端尚未实机启动；`windows/` 仅本机测试载体，不需要构建 Windows 客户端）；`pr-p2p` 为纯 Rust 实现，已通过 `pr-ffi` 导出 `start_p2p_host(FfiP2pHostConfig)` / `start_p2p_guest(FfiP2pGuestConfig)` / `FfiP2pTunnel::{state, stop}` 及 JSON 转换辅助函数并生成 Dart 绑定（`FfiP2pTunnelState` 提供路径、对端地址与本地监听地址），Flutter 客户端已通过 `FrbPrFfiBridge` 接通真实 FFI 调用与错误透传。Flutter `PrFfiBridge` 已新增 `P2pHostConfig`/`P2pGuestConfig`/`P2pTunnelState`/`P2pTunnelHandle` 契约与 `MockPrFfiBridge` 的 `startP2pHost`/`startP2pGuest` 实现及 Dart 单测；设备库右上角已接入 `P2pPage`（控制端/被控端配置、隧道状态展示、控制端一键打开本地转发端口的远程会话），`flutter test` 21/21 通过（含真实 Rust FFI 集成测试）。

## 3. Android 控制端 Flutter 工程（Windows 仅测试载体）

已执行 `flutter create --platforms=windows,android .` 生成 `android/` 原生脚手架与 `windows/` 本机测试载体；交付目标仅为 Android 控制端，Windows 作为被控端无需客户端。实机编译 Android 需安装 Android SDK/NDK 与 `cargo-ndk`（本机当前仍缺）：

```bash
cd apps/flutter
flutter pub get
flutter test
# 构建 libpr_ffi.so 后：
flutter run -d <android-device>
```

原生构建与接入现状：
- **FFI 绑定与真实桥接（已完成）**：已用 `flutter_rust_bridge_codegen` 2.13.0 生成绑定（`crates/pr-ffi/src/frb_generated.rs`、`apps/flutter/lib/src/bridge/generated/`、`apps/flutter/windows/runner/frb_generated.h`，含 freezed 模型），跨语言错误类型为 `FfiError`。`FrbPrFfiBridge`（`apps/flutter/lib/src/bridge/frb_pr_ffi_bridge.dart`）实现 `PrFfiBridge` 并接入 `main.dart`，覆盖局域网发现、`DeviceStore` 设备库持久化、TOFU `known_hosts` 校验/固定（默认 `ApplicationSupportDirectory/devices.json`，设备库页加载/增删/扫描后自动保存）、`SessionManager` 会话/纹理/输入、会话事件轮询（`drainSessionEvents` 映射 `Connecting`/`Authenticating`/`Connected`/`Disconnected`/`ClipboardText`/`HostCertificate`/`AudioPcm`/`AudioVolume`/`AudioPitch`/`AudioClose`/`Frame`/`FramePatch`，`createSession` 透传内存态密码与 `tlsCertSha256Pins`）、P2P 主机/访客隧道与状态查询，以及 `FfiError` 异常透传；动态库查找顺序为 `PR_FFI_LIBRARY_PATH` → 可执行文件同目录 → 工作区 `target/release` → 系统搜索路径。`apps/flutter/windows/runner/CMakeLists.txt` 仅服务于本机测试载体（Windows 构建时自动执行 `cargo build --release -p pr-ffi` 并把 `pr_ffi.dll` 复制到 runner 同目录），不交付 Windows 客户端；Android 需用 `cargo ndk` 将 `libpr_ffi.so` 放入 `android/app/src/main/jniLibs/<abi>/`。已实际构建 `target/release/pr_ffi.dll`，`flutter analyze` 无 error，`flutter test` 21/21 通过（含真实 `SessionManager`（不可达端口驱动真实 RDP/VNC 传输并返回 `Disconnected`、内存态密码/证书指纹透传）/P2P 错误透传/`DeviceStore`/TOFU `known_hosts`/音频后端查询集成测试，以及 `SessionPage` 凭据对话框、事件轮询、音频事件播放/销毁关闭、`Frame` 全帧与 `FramePatch` 增量区域合并渲染、硬件键盘/滚轮/“发送文本”输入法转发、剪贴板远端同步本机与本地剪贴板发送（空剪贴板提示）与主机证书 TOFU 确认重连/拒绝断开 Widget 测试）。Rust FFI 变更后在 `apps/flutter` 重新执行 `flutter_rust_bridge_codegen generate`，中文路径下 build_runner 自动步骤失败时按 `apps/flutter/README.md` 用 `--force-jit` 手动生成。
- **已完成真实协议传输接入（`pr-ffi::SessionManager`）**：每个 RDP/VNC 会话在独立线程的 Tokio `LocalSet` 中完成连接认证、进度事件（`Connecting`/`Authenticating`/`Connected`/`Disconnected`）、远端剪贴板（`ClipboardText`）、桌面尺寸更新、输入转发、动态分辨率与关闭；`create_session(config, password)` 密码仅驻留内存且优先于 `RDP_PASSWORD`/`PR_RDP_PASSWORD`、`VNC_PASSWORD`/`PR_VNC_PASSWORD` 环境变量，`FfiConnectConfig::tls_cert_sha256_pins` 承载 RDP TLS / VNC VeNCrypt TLS 叶子证书与 VNC RSA-AES 主机公钥固定指纹（RSA-AES 主机公钥指纹也可由 `PR_VNC_RSA_HOST_KEY_SHA256`/`VNC_RSA_HOST_KEY_SHA256` 提供，两者共享同一固定指纹列表）；`pr-vnc` 新增 `VncClient::into_parts` 供 `tokio::io::split` 并发读写；Apple 屏幕共享（非当前范围）与 SSH 会话在 `SessionManager` 中显式上报未支持断开原因；未配置指纹时：RDP 在 TLS 失败断开后调用 `pr_rdp::probe_rdp_server_certificate` 探测服务端叶子证书；VNC 在 RSA-AES 主机公钥回调未固定时记录服务端公钥块，或在 VeNCrypt TLS 因未受系统信任失败后调用 `pr_vnc::probe_vencrypt_tls_certificate` 探测叶子证书，随后均推送 `SessionEvent::HostCertificate`（RSA-AES 为 `u32 BE bits || N || E` 公钥块，其 SHA-256 与 UI/known_hosts 指纹一致）并以含 `confirm host fingerprint` 的原因断开；已固定但指纹不匹配时仅断开并提示 `fingerprint mismatch`，不推送 `HostCertificate`。音频解码事件 `AudioPcm`/`AudioVolume`/`AudioClose` 已映射为 `SessionEvent`；回环集成测试位于 `crates/pr-ffi/tests/transport_live.rs`（手写 RFB 3.8 服务端，覆盖连接/剪贴板/输入/关闭及 VNC RSA-AES 主机公钥与 VeNCrypt TLS 证书 TOFU 探测、指纹不匹配拒绝与带引脚重连）与 `rdp_transport_live.rs`（进程内 `ironrdp-server` TLS+NLA，验证指纹固定、进度事件、输入转发、指纹不匹配断开与 `HostCertificate` TOFU 探测后带引脚重连）。
- **已完成设备库持久化**：`DeviceListPage` 启动时通过 `FrbPrFfiBridge.loadDevices()` 恢复 `DeviceStore`（无记录时保留演示设备），添加/扫描/删除后调用 `saveDevices()` 覆盖保存；`MockPrFfiBridge` 保持内存实现供 Widget 测试。
- **已完成主机指纹 TOFU 接入**：`pr-ffi` 新增 `known_hosts_store_load` / `trust_host_key_tofu`，`FrbPrFfiBridge` 提供 `verifyHostKey` / `trustHostKey`（默认读写应用支持目录 `known_hosts.json`），`host_trust_dialog.dart` 新增 `verifyAndConfirmHostTrust` 统一执行“校验 → 首次/变更弹窗 → 用户确认后固定并持久化”。RDP 与 VNC 会话已接入（VNC 覆盖 RSA-AES 主机公钥与 VeNCrypt TLS 叶子证书）：`SessionPage` 收到 `HostCertificate` + `Disconnected` 后关闭旧会话、弹窗确认，接受则固定指纹并以该 pin 重建会话，拒绝则显示 `未信任主机证书（<指纹>）`；Apple 主机公钥的握手期探测接线已标记为非当前范围（当前仅做 Windows 被控端 + Android 控制端）。
- **已完成音频播放桥接**：`PrFfiBridge` 新增 `audioBackendName()` / `openAudioPlayer()`，Dart 契约 `AudioVolumeLevel`（0..=65535）与 `AudioPlayerHandle`（`writePcm`/`setVolume`/`volume`/`setPitch`/`pitch`/`flush`/`close`），`FrbPrFfiBridge` 委托生成的 `FfiAudioPlayer`（其 `set_pitch`/`pitch` 记录 16.16 定点数音调，0x10000 为原始音调）；`SessionAudioPitch` 事件经 `SessionPage` 写入播放器；`MockPrFfiBridge` 的公开 `MockAudioPlayer` 对齐 Rust 行为（空帧忽略、采样率/声道与交错样本校验、关闭后写 PCM 报错、`flush` 幂等、`close` 首次返回 `true` 二次 `false`）并记录 `pcmWrites`/`volumeSets`/`flushCount` 供测试断言；`SessionPage` 已把 `SessionAudioPcm`/`SessionAudioVolume`/`SessionAudioClose` 依次写入延迟打开的 `AudioPlayerHandle`（`writePcm`/`setVolume`/`flush`，单条失败不影响后续），并在 `dispose` 时关闭播放器；`pr-ffi` 对会话队列中待 UI 消费的 `AudioPcm` 事件做背压（最多 128 条或累计 512 KiB PCM，超出时丢弃最早 PCM 并保留音量/关闭控制事件，超过单阈值上限的单块 PCM 直接丢弃），并把相邻同采样率/声道的 PCM 合并进队尾尚未消费的 `AudioPcm` 事件（单事件不超过 512 KiB，保留首块时间戳），减少跨 FFI 事件数量与 Flutter 侧逐块写入开销。
- **已接线与剩余缺口**：RDP/VNC 主机证书/公钥 TOFU 确认、音频事件流与远端帧缓冲事件已从 Rust 会话事件贯通到 Flutter UI（Mock Widget 测试与 Rust 回环测试覆盖）；远端画面当前走软件增量路径：`run_rdp`/`run_vnc` 按约 33ms 节流抓取帧缓冲，首帧或尺寸变化发送 `SessionEvent::Frame { width, height, rgba }` 全帧，之后仅计算变化像素包围盒发送 `SessionEvent::FramePatch { x, y, width, height, rgba }`（队列中待处理帧事件达到 16 条时回退为清空旧帧事件并发送全帧，避免 UI 消费慢时队列膨胀）；Flutter `SessionPage` 将增量合并进本地 RGBA 帧缓冲后以 `decodeImageFromPixels` + `RawImage` 显示；输入侧已补齐硬件键盘转发（`keysym.dart` 映射修饰键/方向键/功能键/数字小键盘与 Unicode keysym，Ctrl+C 等无字符事件用逻辑键标签兜底）、鼠标滚轮转发以及 `session-send-text` 输入法文本对话框（逐字符发送，RDP 下 ASCII 也走 Unicode keysym，`dispose` 时释放仍按下的按键与修饰键）；剪贴板已双向同步：远端 `ClipboardText` 自动写入本机剪贴板并提示，`session-send-clipboard` 读取本机文本经 `SessionManager::send_clipboard_text` 转发（RDP 走 `set_local_clipboard_text` 的 CLIPRDR 格式列表/数据请求，VNC 发送 `ClientCutText`，VNC 回环测试覆盖手机端剪贴板发送与未知会话报错）；Apple 主机公钥的握手期探测与 `HostCertificate` 回传为非当前范围；当前仍待补视频编码压缩与 Android 原生 MediaCodec/SurfaceTexture 零拷贝显示、`AudioPitch` 实际音调调节（事件已映射到 `SessionEvent::AudioPitch`/`SessionAudioPitch` 并由 `FfiAudioPlayer::set_pitch`/`pitch` 记录最近值，平台输出后端暂不改变播放音调），以及真实 Windows 被控端 / Android 控制端设备上的握手、画面与音频播放验证。
- **Windows 被控端（非客户端开发项）**：不开发 Windows 控制端客户端，也不规划 D3D11 客户端纹理任务；Windows 被控端使用系统自带远程桌面服务，联调用 `prdesk probe-rdp` / `prdesk rdp-connect`（见第 2 节）。
- **Android 控制端**：将 `crates/pr-decode/src/android.rs` 经 JNI 接到 `MediaCodec`（默认 H.264 4:2:0 / payload 123），直出 `SurfaceTexture`（`ExternalTextureHandle::AndroidSurfaceTexture`）。
- **音频输出**：当前交付目标为 Android `AudioTrack`（`AudioTrackSink`，手写 JNI C ABI；`crates/pr-media` 中的 Windows WASAPI 为共享内核既有实现，不属于当前 Windows 客户端交付项）。Flutter 事件循环收到 `AudioPcm`/`AudioVolume`/`AudioClose` 时经 `SessionPage` 调用 `AudioPlayerHandle::{writePcm,setVolume,flush}`（`FrbPrFfiBridge` 委托 `FfiAudioPlayer`）；Android `MainActivity.onCreate` 已加载 `libpr_ffi.so` 并调用 native 方法 `prdeskAndroidBindJniEnv`（Rust 导出符号 `Java_com_example_p2p_1remote_1flutter_MainActivity_prdeskAndroidBindJniEnv`，内部调用 `prdesk_android_bind_jni_env`）注册进程级 `JavaVM*`，否则 `open_default_sink()` 返回 `Unimplemented`；修改包名/类名时需同步更新该符号。CLI 可用 `prdesk rdp-connect ... --play-audio` 直接验证。

## 4. 模块接入进度（M2）
- [x] `crates/pr-discovery`：已接入纯 Rust `mdns-sd` 0.23（`Apache-2.0 OR MIT`）
- [x] `crates/pr-rdp`：已接入 `ironrdp` 0.18 真实 TPKT/X.224 `ConnectionRequest` / `ConnectionConfirm` 编解码与协商流程，并实现真实 `RdpSession::connect` / `connect_with_timeout`（TCP → X.224 → `ironrdp-tls` 0.3 `rustls-ring` TLS 升级 → 可选 NLA/CredSSP（NTLM，CredSSP 交互期间拒绝 KDC/Kerberos 网络请求）→ 能力交换与连接激活）；TLS 支持系统根证书+域名严格校验（失败时提示服务器叶子证书 SHA-256 以便 TOFU 固定），或通过 `tls_cert_sha256_pins` 固定指纹且未通过前不发送任何 RDP 数据/凭据；`connect` 返回 `RdpConnectionInfo`（安全协议、桌面尺寸、通道 ID、TLS 证书指纹）；凭据仅由调用方传入不落盘。并接入 `ironrdp-session` 活跃阶段：连接成功后创建 `ActiveStage` 与 `RgbA32` 帧缓冲，`RdpSession::next_events` 持续处理服务端 PDU 并输出 `RdpSessionEvent`（图形更新区域、指针默认/隐藏/位置/位图、登录完成、会话 ID、剪贴板文本、EGFX 帧完成 `EgfxFrameComplete`、桌面尺寸变更（自动重激活完成）、终止），`framebuffer`/`framebuffer_dimensions` 暴露当前帧缓冲；启用 ironrdp `dvc`/`displaycontrol` features 并接入 `ironrdp-egfx` 0.5：连接时挂载 `DrdynvcClient` + `DisplayControlClient` + `GraphicsPipelineClient`（`RdpConfig::enable_egfx_h264` 同时设置 `SUPPORT_DYN_VC_GFX_PROTOCOL`），默认不内置软件 H.264 解码器因此仅宣告 V8 能力并走非 AVC 表面更新软件解码/合成（`egfx_active`/`egfx_total_frames_decoded` 查询状态），可通过 `RdpSession::with_egfx_h264_decoder_factory` 注入每表面一个的 `H264Decoder` 工厂以启用 AVC420/AVC444，`poll_egfx_decoder` 供异步解码器驱动回填帧缓冲，`RdpSession::resize` 经 MS-RDPEDISP 发送单主屏布局请求（要求 Display Control 通道就绪），收到 `DeactivateAll` 时用保存的 `ConnectionActivationFactory` 自动驱动 Deactivation-Reactivation 序列、调用 `ActiveStage::reactivate` 并按新桌面尺寸重建帧缓冲、更新 `RdpConnectionInfo` 与 `RdpConfig`；`send_input`/`release_all_input` 经 `ironrdp-input` 映射 `InputEvent`（指针移动/按键/滚轮、X11 keysyms 与 ASCII 到 PC set-1 扫描码、Unicode/原始 keycode）并通过 fast-path 输入发送。并接入 `ironrdp` CLIPRDR 文本剪贴板（`RdpConfig::enable_clipboard` 挂载 `CliprdrClient` 与共享后端，支持 `set_local_clipboard_text` 广播 `CF_UNICODETEXT` 格式列表并在 Ready 后响应服务端 `FormatDataRequest`，`next_events` 输出 `RdpSessionEvent::ClipboardText` 并自动请求服务端文本；并接入 `ironrdp` `rdpsnd` feature 音频输出（`RdpConfig::enable_audio` 同时挂载静态 `Rdpsnd` 与 `DrdynvcClient` 的 `AUDIO_PLAYBACK_DVC` / `AUDIO_PLAYBACK_LOSSY_DVC`，宣告 16-bit PCM 48k/44.1k 立体声与单声道格式，经 `AudioDecoder` 将 PCM/G.711/ADPCM/GSM 6.10 解码为交织 i16 PCM，`next_events` 输出 `RdpSessionEvent::{AudioPcm,AudioVolume,AudioPitch,AudioClose}`，`audio_format`/`audio_decoded_chunks` 查询状态，音量/音调/关闭以事件通知平台层）；配套进程内 `ironrdp-server` 回环集成测试（指纹固定 TLS 成功、指纹不匹配拒绝、严格校验拒绝自签名并提示指纹、混合 NLA 成功、错误密码拒绝、位图更新写入帧缓冲、指针/按键/滚轮回环输入转发、双向 Unicode 文本剪贴板交换、DISP 分辨率请求转发到服务端显示回调、服务端 Resize 触发自动重激活且新尺寸帧缓冲/图形更新/输入转发可用、EGFX V8 未压缩表面区域合成与增量区域事件/帧确认、注入 `H264Decoder` 工厂后协商 AVC420 帧解码写入帧缓冲、RDPSND 静态通道与动态 AUDIO_PLAYBACK_DVC 格式协商/PCM 解码/WaveConfirm/音量/关闭回环）；并按 Ferry `RDPClient` 补齐 Windows 被控场景能力：`RdpConfig::enable_rdpei`（默认开启，挂载 `RdpeiClient` V300/10 触点）与 `rdpei_state`/`send_touch_event`/`send_pen_event`（多点触摸状态机、笔压力/倾斜/旋转、重述未变化接触、`release_all_input` 自动取消接触）；`RdpConnectionInfo::tls_server_certificate`（叶子证书 SHA-256/SHA-1/主题 CN，最简 ASN.1 DER 解析，严格校验失败文案同时提示三种信息）；`with_progress_callback`/`current_progress` 上报 `RdpConnectProgress::{Login{nla},Session,Resizable,Logon}`；`last_end_reason` 结构化结束原因（Closed/Transport/Timeout/Tls/Login/Negotiation/NlaRequired/TlsIncompatible/Rejected/Expired/NoRights/TakenOver/AccountRestricted/LockedOut/ProtocolError/Other）与 `RdpSessionEvent::LogonError`（服务端登录错误 NTSTATUS 映射）；回环测试覆盖触摸/笔编码、进度顺序、EOF/协商失败/超时结束原因、证书身份与 `probe_rdp_server_certificate` 证书探测（待补：富文本与文件剪贴板；Apple TOFU 探测为非当前范围）、`prdesk rdp-connect` 联调命令（支持 `--frames`/`--dump-ppm`/`--play-audio`）；已接入平台音频输出后端（Android AudioTrack 通过假 JNI 函数表单测验证 JNI 槽位与调用约定，待实机联调；Windows WASAPI 为共享内核既有实现，不属于当前 Windows 客户端交付项）；待补真实 Windows 11 被控端实机验证（含 Android MediaCodec 硬解接入与 EGFX 实机验证、RDPSND/DVC 音频实机验证）、Android AudioTrack 实机联调（Flutter `FfiAudioPlayer` 事件循环接线已完成）、剪贴板文件/非文本格式与慢速路径输入
- [x] `crates/pr-ssh`：已接入 `russh` 0.66（`ring` 后端，`Apache-2.0`）、隧道/PTY 管理与 RFC 4253 banner 读取，并实现真实 `SshClient`（`check_server_key` 主机公钥 SHA-256 固定回调、`None`/密码/私钥文件认证、远程命令执行、PTY+Shell 交互读写与窗口调整、`direct-tcpip` 本地端口转发 `serve_local_forward`、连接/认证总超时）与 SFTP v3 客户端 `SftpClient`（`SshClient::open_sftp` 启动 `sftp` 子系统并完成 INIT/VERSION 协商，支持 `canonicalize`/`stat`/`list_dir`/`read_file`/`write_file`/`create_dir`/`remove_file`/`remove_dir`，含包长校验与错误码映射），配套进程内 `russh::server` 回环集成测试（含虚拟 SFTP 服务端）、`prdesk ssh-connect`/`prdesk sftp-ls` 联调命令与 `crates/pr-ssh/tests/live_ssh.rs` 环境变量驱动 live 测试（可选 `PRDESK_SSH_SFTP_PATH`）；待补真实 SSH 服务端实机验证记录与 Flutter UI 接线
- [x] `crates/pr-vnc`：已实现 RFB 3.8 握手、常用消息编解码、`Framebuffer`（`Raw`/`CopyRect`/`DesktopSize`）、`Tight` 控制字节/紧凑长度/密钥位序规整、`TpixelCodec` 按协商 `PixelFormat` 解析 TPIXEL（32bpp depth-24 8-bit 紧凑 3 字节 `[R,G,B]`，其余真彩格式回落完整 `PIXEL`）、`TightDecoderState` 4 条持久化 zlib 流驱动的 `Tight Fill` 与 `Tight Basic`（Copy/调色板/Gradient，控制字节 reset 掩码对所有子编码生效）、`Tight JPEG` 子编码（`jpeg-decoder` 0.3 纯 Rust 解码并校验尺寸，默认编码列表声明 JPEG Quality Level 伪编码 -23），以及 `ZrleDecoderState`（持久 zlib 流、按协商像素格式解析 CPIXEL、64×64 tile 的 Raw/Solid/Packed Palette/Plain RLE/Palette RLE，`VncDecoderState` 统一复用），以及 `vencrypt` 模块的 VeNCrypt 0.2 版本/子类型协商、`rustls` 0.23（`ring` 后端）TLS 升级（支持系统根证书或服务器叶子证书 SHA-256 指纹固定/TOFU）、`X509Vnc`/`X509Plain`/`X509None` 与 `Plain` 子类型认证（VNC auth DES-ECB、Plain 凭据负载）、`SecurityResult` 及 `VncTransport`（`Plain`/`Tls`）统一读写；以及 `VncSession::handshake_vnc_auth` 独立 VNC auth 握手（DES-ECB 挑战响应）、`rsa_aes` 模块的 RSA-AES 安全类型（RA2/RA2ne/RA2_256/RA2ne_256，RSA PKCS#1 v1.5 密钥与随机数交换、SHA-1/SHA-256 派生 AES-128/256-EAX 分帧流、公钥哈希确认、UserPass/Pass 凭据传输、主机公钥 SHA-1/RealVNC 展示指纹与 SHA-256 指纹回调校验，RA2ne 认证后恢复明文传输）；匿名 TLS 子类型（257–259）因 rustls 不支持而返回 `Unimplemented`；以及 `VncSession` 解码器消息循环（`VncEvent::{FramebufferUpdated,Bell,ClipboardText}`、`read_server_message` 分发并丢弃 `SetColourMapEntries`、每次 `FramebufferUpdate` 后发送增量请求且 `DesktopSize` 后改为非增量新尺寸请求、`connect` 持续循环至服务端 EOF）；以及 `VncClient`/`VncTcpClient` TCP 认证驱动（`handshake` 自动按服务端选择分发 `None`/`VncAuth`/`VeNCrypt`/RSA-AES 认证、统一 `VncClientTransport` 读写与加密/证书指纹查询、`connect`/`connect_with_timeout` 覆盖连接+认证总超时、输入事件/剪贴板/增量刷新请求与 `run` 解码循环、RSA 主机公钥回调在读取公钥后立即校验且早于凭据要求与客户端密钥发送、凭据仅来自调用方/环境变量）、`probe_vencrypt_tls_certificate`（RFB/VeNCrypt X509 协商 + `rustls` 握手捕获服务端叶子证书 DER 与 SHA-256，不发送凭据，供 `pr-ffi` 在 TLS 未受信任时进行 TOFU 探测），以及 `prdesk vnc-connect` 真机联调命令、`crates/pr-vnc/tests/live_vnc.rs` 环境变量驱动 live 测试与 `VncClient::into_parts`（供 `pr-ffi` 拆分读写并发驱动真实 VNC 会话，已通过手写 RFB 3.8 回环测试覆盖连接/剪贴板/输入/DesktopSize 刷新/关闭），待补真实服务端实机验证记录、凭据钥匙串/UI
- [x] `crates/pr-p2p`：已实现自建 P2P 隧道（TCP/UDP 同端口信令、NAT 地址观测、UDP 打洞、可靠有序 UDP 消息通道、TCP 中继回退与一次性 relay token、多流 TCP 隧道），含 12 个单元测试与 5 个集成测试（直连且停服后仍可收发、强制中继回退、错误令牌拒绝、直连与中继多流并发及半关闭回显压测），并对数据面做了加固（Windows UDP 瞬态接收错误不再直接断开、保活/对端静默超时检测、关闭通知、瞬态发送校验、目标连接超时、服务端单连接单房间与握手超时）；已接入 `prdesk p2p-serve`/`p2p-host`/`p2p-connect` 完成本机 CLI 直连实测；已通过 `pr-ffi` 导出主机/访客隧道启动与句柄契约（令牌 `Debug` 脱敏，新增 4 个 FFI 集成测试）；Flutter 侧已通过 `FrbPrFfiBridge` 接通真实 FFI 并完成 Dart 集成测试，待实机 NAT 公网联调
- [x] `apps/flutter`：已完成设备库（扫描/筛选/增删）、远程会话页（手势/粘性修饰键/分辨率切换）、P2P 远程连接页（控制端/被控端、本地转发会话入口）、SSH 终端页占位、客户端设置页、TOFU 主机指纹确认弹窗及基础测试文件；已完成 flutter_rust_bridge 2.13.0 绑定生成（Rust/Dart/Windows C 头与 freezed 模型）与 Android 原生工程脚手架（`windows/` 仅本机测试载体，不交付 Windows 客户端）；`FrbPrFfiBridge` 已接入 `main.dart` 并通过真实 Rust FFI 集成测试，Windows CMake 仅用于测试载体构建并复制 `pr_ffi.dll`，设备库已接入 `DeviceStore` 持久化并由 `DeviceListPage` 自动加载/保存，主机公钥 TOFU 校验/固定/`known_hosts.json` 持久化与确认弹窗流程已接入桥接层，音频播放器契约 `AudioPlayerHandle` 与 `FrbPrFfiBridge.openAudioPlayer()` 已接入，`SessionPage` 连接前弹出内存态密码/TLS 指纹对话框（不落盘）、轮询会话事件展示连接/认证/断开原因与桌面尺寸、收到 `HostCertificate` 后弹窗确认并以固定指纹重连（拒绝则断开）、把音频事件写入播放器并在销毁时关闭，并通过 `SessionEvent::Frame`/`SessionEvent::FramePatch` 合并后以 `RawImage` 显示远端 RGBA 软件帧，支持硬件键盘/滚轮/输入法文本转发（`keysym.dart` 辅助映射、Ctrl+C 兜底、销毁释放按键）与双向剪贴板同步（远端自动写入本机、`session-send-clipboard` 发送本地文本到远端），`flutter analyze` 无 error、`flutter test` 21/21 通过；待安装 Android SDK/NDK 与 `cargo-ndk` 后构建 APK，并在真实 Windows 被控端 + Android 控制端上验证真实握手 TOFU、输入、剪贴板、画面与音频播放；不构建/交付 Windows 客户端；Apple 主机公钥 TOFU 探测接线已标记为非当前范围
