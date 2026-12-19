# p2p-remote

「被控端零安装」跨平台远程桌面客户端（局域网优先，异地组网 tsnet + 自建 DERP 放 M4）。

> **当前产品范围**：只做 **Windows（被控端）与 Android（控制端）** 之间的远程连接。Windows 端不需要开发/安装控制端客户端（被控端零安装，使用 Windows 自带远程桌面服务）；Flutter 客户端仅面向 Android 控制端交付，`apps/flutter/windows/` 仅作为开发机的本机测试载体。Apple 屏幕共享、Apple 主机公钥 TOFU 探测及 `apps/apple` 相关能力为非当前范围。

## 分工范围

- **本仓库当前负责（我们）**：
  - 共享 Rust 内核：`crates/pr-*`（协议、媒体、网络、解码抽象、FFI）
  - 调试工具：`apps/cli`（`prdesk`）、`tools/pcap`
  - **Android 控制端客户端**：`apps/flutter`（Android MediaCodec/SurfaceTexture；`windows/` 仅本机开发测试载体，不属于交付范围）
- **协作团队负责（他人）**：
  - **macOS & iOS/iPadOS 客户端**：`apps/apple`（SwiftUI + Metal + VideoToolbox + AudioToolbox），通过 `crates/pr-ffi` 接入同一套 Rust 内核。

## 目录结构

```
p2p-remote/
├─ Cargo.toml
├─ crates/
│  ├─ pr-core/        # 会话管理、统一事件/帧模型、配置
│  ├─ pr-apple/       # RFB 003.889：认证(RFC 5054 4096-bit SRP)、TOFU、记录层、虚拟显示器、输入、剪贴板、重连
│  ├─ pr-media/       # SRTP/SRTCP、H.264/HEVC DONL 重组、RTCP 反馈、音频/AV 同步抽象与 Windows WASAPI / Android AudioTrack 平台音频输出
│  ├─ pr-vnc/         # RFB 3.8：握手、常用消息编解码、RGBA32 帧缓冲(Raw/CopyRect/DesktopSize)、Tight 辅助与密钥规整
│  ├─ pr-rdp/         # IronRDP 0.18：X.224 协商 + 真实 TLS（指纹固定/严格校验，回报 SHA-256/SHA-1/CN 证书身份）/NLA 连接与能力交换、活跃会话、EGFX 图形管线（V8 软件解码 + 可注入 H.264 解码器/AVC420）、CLIPRDR 文本剪贴板、DISP 动态分辨率与自动重激活、RDPSND/AUDIO_PLAYBACK_DVC 音频解码（PCM 输出）、MS-RDPEI 触摸/笔输入、连接进度回调与结构化结束原因
│  ├─ pr-ssh/         # russh 0.66（ring 后端）：配置、PTY、隧道管理、RFC 4253 banner 读取
│  ├─ pr-decode/      # 解码 trait、统一编码回退协商（H.264 4:2:0 / payload 123）、Windows/Android 骨架
│  ├─ pr-net/         # 网络抽象：直连 TCP（含超时）/ UDP 保活；M4 接 tsnet
│  ├─ pr-p2p/         # 自建 P2P：TCP/UDP 单端口信令、UDP 打洞直连（保活/对端超时检测）、TCP 中继回退与多流隧道
│  ├─ pr-discovery/   # mDNS/Bonjour（mdns-sd 0.23：_rfb._tcp、_rdp._tcp）
│  └─ pr-ffi/         # FFI 出口（flutter_rust_bridge 2.13.0 绑定已生成，含局域网发现/会话/TOFU/输入分发/P2P 隧道）
├─ apps/
│  ├─ cli/            # prdesk 命令行（list / connect / probe-* / rdp-connect / vnc-connect / ssh-connect / sftp-ls / p2p-serve / p2p-host / p2p-connect）
│  ├─ flutter/        # Android 控制端客户端（设备库、会话页、P2P 连接页、SSH 终端页、设置页、TOFU 弹窗、桥接契约与 Mock、Widget 测试；windows/ 仅测试载体）
│  └─ apple/          # macOS / iOS 客户端占位（由 Apple 团队维护）
├─ go/tailnet/        # M4：tsnet 包装
├─ tools/pcap/        # 纯 Rust libpcap 解析与记录层解密工具
├─ tests/vectors/     # 协议测试向量
└─ docs/              # PLAN.md、protocol-notes.md、WINDOWS_ANDROID_HANDOFF.md、ADR
```

## 快速验证与局域网探测

```bash
# 静态检查与全量测试（当前 174 / 174 通过，另有 2 个需真实服务端的 #[ignore] 联调测试）
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 局域网多协议探测（5 秒连接超时）
cargo run -p prdesk -- list
cargo run -p prdesk -- connect <Mac-IP> -u <用户名> --h264-only
cargo run -p prdesk -- probe-rdp <Windows-IP> -u <用户名>
RDP_PASSWORD=... cargo run -p prdesk -- rdp-connect <Windows-IP> -u <用户名> \
  [--tls-cert-sha256 <64hex>] [--frames 1] [--dump-ppm frame.ppm] [--play-audio]
cargo run -p prdesk -- probe-vnc <VNC-IP>
cargo run -p prdesk -- probe-ssh <SSH-IP>
```

## 自建 P2P 远程通道（可直接实测）

`pr-p2p` 用一个端口同时提供 TCP 信令/中继与 UDP 打洞协调；两端先尝试 UDP 打洞直连，失败自动回退 TCP 中继。房间令牌只从环境变量读取，服务端不保存明文令牌，仅转发双端 HMAC 证明。

```bash
# 终端 1：信令 + 中继服务端（云主机或局域网机器，放行 TCP+UDP 7000）
cargo run -p prdesk -- p2p-serve --listen 0.0.0.0:7000

# 终端 2：被控端（如 Windows 主机）注册房间并暴露本地 RDP 服务
P2P_TOKEN=... cargo run -p prdesk -- p2p-host \
  --server <server-ip>:7000 --room demo --target 127.0.0.1:3389

# 终端 3：控制端加入房间，本地 127.0.0.1:13389 转发到被控端目标服务
P2P_TOKEN=... cargo run -p prdesk -- p2p-connect \
  --server <server-ip>:7000 --room demo --listen 127.0.0.1:13389

# 随后连接本地转发端口即可（也可以用 VNC 5900 / SSH 22 / 任意 TCP 服务）
RDP_PASSWORD=... cargo run -p prdesk -- rdp-connect 127.0.0.1 --port 13389 -u <用户名>

# 防火墙限制 UDP 或调试中继时可跳过打洞（两端都加）
#   --force-relay
```

## 当前状态与下一步

- **已完成**：共享 Rust 内核 M0 离线管线 + M1 能力回退/剪贴板/输入源/重连 + M2 真实协议库接入（`mdns-sd`、`ironrdp` 真实 TLS/NLA 连接 + 活跃会话图形更新/键鼠/滚轮输入转发 + EGFX 动态通道（V8 非 AVC 表面更新合成/帧确认与 `EgfxFrameComplete` 事件，并可通过 `EgfxH264DecoderFactory` 注入解码器启用 AVC420）+ CLIPRDR Unicode 文本剪贴板 + DISP 动态分辨率请求与 DeactivateAll 自动重激活 + RDPSND/AUDIO_PLAYBACK_DVC 音频协商与 PCM 解码事件（`AudioPcm`/`AudioVolume`/`AudioPitch`/`AudioClose`）、`russh` + SFTP、`pr-vnc` RFB 3.8/VeNCrypt/RSA-AES/Tight/ZRLE）+ `pr-rdp` 对照 Ferry `RDPClient` 补齐的能力（MS-RDPEI 触摸/笔输入 `enable_rdpei`/`rdpei_state`/`send_touch_event`/`send_pen_event`/`release_all_input` 取消接触、`RdpConnectionInfo::tls_server_certificate` 证书 SHA-256/SHA-1/CN 身份、`with_progress_callback` 的 `RdpConnectProgress::{Login,Session,Resizable,Logon}`、`RdpEndReason` 结束原因与 `RdpSessionEvent::LogonError`）+ `pr-media` 平台音频输出后端（Windows WASAPI 共享模式 `AUTOCONVERTPCM`、Android `AudioTrack` 手写 JNI 绑定与 `set_java_vm_from_jni_env`/`prdesk_android_bind_jni_env` 注册、音量缩放、采样率/声道切换自动重建、`FfiAudioPlayer`、`prdesk rdp-connect --play-audio`）+ `pr-ffi` 跨语言契约（`SessionManager` 已接入真实协议传输：每个 RDP/VNC 会话在独立线程的 Tokio `LocalSet` 中完成连接认证、进度事件（`Connecting`/`Authenticating`/`Connected`/`Disconnected`）、远端剪贴板（`ClipboardText`）、桌面尺寸更新、输入转发、动态分辨率与关闭；`create_session(config, password)` 密码仅驻留内存且优先于 `RDP_PASSWORD`/`PR_RDP_PASSWORD`、`VNC_PASSWORD`/`PR_VNC_PASSWORD` 环境变量，`FfiConnectConfig::tls_cert_sha256_pins` 承载 RDP TLS / VNC VeNCrypt TLS 叶子证书与 VNC RSA-AES 主机公钥固定指纹（RSA-AES 主机公钥指纹也可由 `PR_VNC_RSA_HOST_KEY_SHA256`/`VNC_RSA_HOST_KEY_SHA256` 提供）；`pr-vnc` 新增 `VncClient::into_parts` 供 `tokio::io::split` 并发读写；Apple 屏幕共享与 SSH 会话在 `SessionManager` 中显式上报未支持断开原因；新增回环集成测试 `crates/pr-ffi/tests/transport_live.rs`（手写 RFB 3.8 服务端，覆盖连接/剪贴板/输入/`Frame` 帧缓冲事件/关闭及 VNC RSA-AES 主机公钥与 VeNCrypt TLS 证书 TOFU 探测后带引脚重连）与 `rdp_transport_live.rs`（进程内 ironrdp-server TLS+NLA，验证指纹固定、进度事件、位图更新触发 `Frame` 帧缓冲事件、输入转发、指纹不匹配断开与未固定指纹时的证书 TOFU 探测）；未配置指纹时 `run_rdp` 在 `RdpEndReason::Tls` 后调用 `pr_rdp::probe_rdp_server_certificate` 探测服务端叶子证书，`run_vnc` 在 RSA-AES 主机公钥未固定或 VeNCrypt TLS 未通过系统信任时分别通过主机公钥回调与 `pr_vnc::probe_vencrypt_tls_certificate` 探测，两者均经 `HostCertificate` 事件回传 UI，确认后以该指纹重连（指纹不匹配仅断开且不推送 `HostCertificate`）；RDPSND/AUDIO_PLAYBACK_DVC 的 `AudioPcm`/`AudioVolume`/`AudioClose` 已映射为 `SessionEvent` 并由 Flutter 写入 `AudioPlayerHandle`，待 UI 消费的 `AudioPcm` 队列限制为最多 128 条或累计 512 KiB（超出丢弃最早 PCM 并保留控制事件；相邻同采样率/声道的 PCM 合并进队尾未消费事件以减少跨 FFI 事件数量）；`AudioPitch` 已映射为 `SessionEvent::AudioPitch`/`SessionAudioPitch` 并由 `FfiAudioPlayer::set_pitch`/`pitch` 记录（平台输出后端暂不改变实际音调））+ `apps/flutter` Android 控制端 UI 与 `flutter_rust_bridge.yaml` 配置 + `pr-p2p` 自建 P2P（TCP/UDP 同端口信令、UDP 打洞与可靠有序数据通道、TCP 中继回退、多流隧道，已接入 `prdesk p2p-serve/p2p-host/p2p-connect` 并完成本机直连 CLI 实测，并向 `pr-ffi` 导出 `start_p2p_host`/`start_p2p_guest`/`FfiP2pTunnel` 等客户端契约）+ 已用 `flutter_rust_bridge_codegen` 2.13.0 生成 `pr-ffi` 跨语言绑定（`crates/pr-ffi/src/frb_generated.rs`、`apps/flutter/lib/src/bridge/generated/*`、`apps/flutter/windows/runner/frb_generated.h`，包含 `DeviceStore`/`SessionManager`/`FfiAudioPlayer`/P2P 隧道与 `FfiError` 异常类型及 freezed Dart 模型）+ 已补齐 `apps/flutter` 的 Android 原生工程脚手架（`windows/` 仅本机测试载体，不交付 Windows 客户端），新增 `FrbPrFfiBridge` 把 `main.dart` 与真实 FRB 绑定接通（动态库加载顺序：`PR_FFI_LIBRARY_PATH` → 可执行文件同目录 → 工作区 `target/release`），Windows CMake 仅用于本机测试载体，构建时自动执行 `cargo build --release -p pr-ffi` 并复制 `pr_ffi.dll`（不交付 Windows 客户端）；已实际构建 `target/release/pr_ffi.dll` 并通过真实 Rust FFI 集成测试；设备库已接入 Rust `DeviceStore` 持久化（默认写入应用支持目录 `devices.json`，不含任何凭据），主机公钥 TOFU 与音频播放器（`AudioPlayerHandle`/`FfiAudioPlayer`）桥接层已接入；`FrbPrFfiBridge` 已透传 `createSession` 的内存态密码与 `tls_cert_sha256_pins` 并新增 `drainSessionEvents` 映射 Rust 会话事件（含 `HostCertificate` 与音频事件），`SessionPage` 连接前弹出凭据对话框（密码与可选证书指纹均不落盘）、轮询展示连接/认证/断开原因与桌面尺寸变化，收到 `HostCertificate` 后经 `verifyAndConfirmHostTrust` 弹窗确认并以确认的指纹重连、拒绝则断开，并把 `AudioPcm`/`AudioVolume`/`AudioPitch`/`AudioClose` 依次送入 `AudioPlayerHandle`（`writePcm`/`setVolume`/`setPitch`/`flush`，页面销毁时关闭播放器）；新增 `SessionEvent::Frame { width, height, rgba }` 远端帧缓冲快照事件与 `SessionEvent::FramePatch { x, y, width, height, rgba }` 增量区域事件（RGBA8）：`run_rdp` 在 `GraphicsUpdate`/`EgfxFrameComplete`/`DesktopResized` 后按约 30fps 节流抓取 `RdpSession::framebuffer`、`run_vnc` 在 `FramebufferUpdated` 后按同样节流抓取 `Framebuffer::as_bytes`，首帧/尺寸变化发全帧，之后仅计算变化像素包围盒发增量区域（待处理帧事件达到 16 条时回退为全帧并清理旧增量，避免 UI 消费慢时队列膨胀），`SessionPage` 将全帧/增量合并进本地帧缓冲后经 `decodeImageFromPixels` 解码并用 `RawImage` 显示（无外部纹理时的软件显示路径）；`SessionPage` 支持硬件键盘转发（字符/Unicode keysym、方向键/功能键/数字小键盘/修饰键，Ctrl+C 等无字符快捷键用逻辑键标签兜底）、鼠标滚轮转发与“发送文本”输入法对话框（逐字符发送，支持中文/任意文本，RDP 下 ASCII 走 Unicode keysym），失去焦点或销毁时释放仍按下的按键；`SessionPage` 剪贴板同步：远端 `ClipboardText` 自动写入本机剪贴板，工具栏“发送剪贴板”读取本机文本经 `SessionManager::send_clipboard_text` 转发（RDP 走 CLIPRDR `set_local_clipboard_text`，VNC 走 `ClientCutText`）；`flutter analyze` 无 error、21 个 Flutter 测试通过。
- **下一步（需真实 Windows 被控端与 Android 设备/SDK 环境）**：
  1. 在真实 Windows 被控端上运行 `prdesk probe-rdp` / `prdesk rdp-connect` 联调与抓包对照（`pr-pcap` 校准线缆字节序）。
  2. 准备好 Android SDK/NDK 与 `cargo-ndk` 后构建 Android APK（将 `libpr_ffi.so` 放入 `android/app/src/main/jniLibs/<abi>/`），在真实 Windows 被控端 + Android 控制端上联调 RDP 证书 TOFU 确认与重连、键鼠/输入法/剪贴板、画面显示与音频播放（`AudioPcm`/`AudioVolume`/`AudioClose` → `FfiAudioPlayer` → Android AudioTrack）。`windows/` 目录仅作本机 Widget/FFI 测试载体，不构建、不交付 Windows 客户端。Rust FFI 变更后重新运行 `cd apps/flutter && flutter_rust_bridge_codegen generate`（中文路径下 build_runner 自动步骤失败时见 `apps/flutter/README.md`）。
  3. 接入 Android JNI `MediaCodec` 硬解与 `SurfaceTexture` 零拷贝显示（可选优化增量区域/视频编码压缩）。
  4. 在真实 Windows 11 RDP 被控端与 Android 设备上联调 RDPSND/DVC 音频播放（`MainActivity.onCreate` 已自动注册 `JNIEnv*`/`JavaVM*`；Flutter `SessionPage` 已将音频事件接入 `AudioPlayerHandle`，待实机验证）。
  5. 在 Windows 被控端 + Android 控制端实机上通过 `FrbPrFfiBridge` 实测 NAT 后的 P2P 公网打洞与中继回退（本机仍缺 Android SDK，尚未实机启动 Android 客户端）。
