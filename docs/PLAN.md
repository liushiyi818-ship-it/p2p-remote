# p2p-remote 执行与开发方案 v1

> 依据：`research/ferry-调研.md`（Ferry 1.0.9 静态分析 + 开源实现调研）。
> 优先级（用户 2026-12-17 决定）：**先在局域网把端到端功能打通，异地组网（内置 Tailscale + 自建 DERP）放最后。**

## 0. 目标与范围

> **当前产品范围（2026-12-19）**：仅做 **Windows（被控端）与 Android（控制端）** 之间的远程连接。Apple 屏幕共享（`pr-apple`）、Apple 主机公钥 TOFU 探测及 macOS/iOS 客户端为非当前范围；下方 Apple/Mac 相关里程碑仅保留为原始规划参考。
做一个类似 Ferry 的「被控端零安装」远程桌面客户端，**客户端覆盖 Windows、Linux、macOS、iPhone、iPad、安卓**。

| 被控端 | 协议 | 被控端要装什么 |
|---|---|---|
| Mac（Apple 芯片，macOS 14+） | Apple 屏幕共享高性能模式（RFB 003.889 + HEVC/H.264 over SRTP/UDP） | 无，打开系统「屏幕共享」 |
| Mac（Intel / 旧系统） | Apple 屏幕共享标准模式 | 无 |
| Windows 专业版/企业版 | RDP（IronRDP） | 无，打开远程桌面 |
| Windows 家庭版、Linux | RustDesk 协议（v2）或 VNC | RustDesk / VNC 服务 |
| 任意 | SSH 终端 + SFTP | sshd |

不做：被控端程序、屏幕采集编码、多人协作。

## 1. 总体架构
```
┌─────────────── UI 层 ───────────────┐
│ apps/apple   SwiftUI + Metal          (iOS / iPadOS / macOS)
│ apps/flutter Flutter + 原生纹理       (Windows / Linux / Android)
│ apps/cli     prdesk 命令行 + winit/wgpu 调试窗口（M0 用）
└───────────────┬─────────────────────┘
        FFI：uniffi（Swift/Kotlin） / flutter_rust_bridge（Dart）
┌───────────────┴─────────────────────┐
│ crates/  Rust 内核（tokio）            │
│  pr-core      会话管理、统一事件/帧模型、配置   │
│  pr-apple     RFB 003.889：认证、记录层、虚拟显示器、输入、剪贴板 │
│  pr-media     SRTP/SRTCP、RTP 重组(Apple RFC7798 变体/H.264 FU-A)、RTCP 反馈、AAC-ELD 抽象 │
│  pr-vnc       RFB 3.8 标准：VNC auth、VeNCrypt、RSA-AES、Tight/ZRLE │
│  pr-rdp       IronRDP 包装（NLA/CredSSP、EGFX H.264、剪贴板、动态分辨率） │
│  pr-ssh       russh 终端 + SFTP          │
│  pr-decode    解码 trait + 平台实现（VideoToolbox/MediaCodec/D3D11VA/VAAPI/FFmpeg） │
│  pr-net       网络抽象：直连 TCP/UDP；M4 接 tsnet │
│  pr-discovery mDNS/Bonjour（_rfb._tcp、_rdp._tcp） │
└───────────────┬─────────────────────┘
┌───────────────┴─────────────────────┐
│ go/tailnet  tsnet 包装（c-archive / gomobile），提供 TCP dial + UDP ListenPacket │  ← M4
└─────────────────────────────────────┘
```
设计原则：
1. **内核不碰 UI，也不直接画图**：内核往外送「已解码帧（平台纹理句柄或 CPU 缓冲）+ 光标 + 音频 PCM + 事件」，UI 层只负责显示和采集输入。
2. **解码放平台层**：通过 `trait VideoDecoder` 注入，苹果端用 VideoToolbox，安卓用 MediaCodec，桌面用 FFmpeg（硬解优先）。
3. **网络通过 `pr-net` 抽象**：M0–M3 用系统 socket，M4 换成 tsnet，协议代码不用改。
4. **许可**：只引入 MIT/Apache/BSD 依赖。zDesk、rootshellVNC（MIT）可以借鉴代码，需保留版权声明；iShareScreen、pippin、macvnc、OpenScreens（AGPL/GPL）**只读文档，不抄代码**。

## 2. 关键技术决定
| 决定 | 选择 | 理由 |
|---|---|---|
| 内核语言 | Rust 1.9x + tokio | 全平台、可做 FFI，Ferry 本身也是 Rust 核心 |
| Mac 视频编码 | 默认请求 HEVC 4:4:4（4 条带）；设备不支持 4:4:4 硬解时只报 payload 123，拿 H.264 4:2:0 整帧 | 安卓、AMD 都能硬解 |
| RDP | IronRDP（Apache-2.0） | Ferry 同款，维护活跃 |
| SSH | russh + russh-sftp | 纯 Rust |
| 加密库 | RustCrypto（aes、cbc、sha1、sha2、pbkdf2、hmac）、num-bigint（SRP）、rsa | 纯 Rust 交叉编译方便 |
| 桌面/安卓 UI | Flutter | 一套代码三端，RustDesk 已验证这条路 |
| 苹果 UI | SwiftUI + Metal | 追求 Ferry 级体验，VideoToolbox 直出纹理 |
| 异地组网 | 内置 tsnet + 可选 Headscale + 自建 DERP | 只装一个 App，M4 再做 |

## 3. 仓库结构
```
p2p-remote/
├─ Cargo.toml                 # workspace
├─ crates/pr-core|pr-apple|pr-media|pr-vnc|pr-rdp|pr-ssh|pr-decode|pr-net|pr-discovery|pr-ffi
├─ apps/cli/                  # prdesk：M0 主力测试工具
├─ apps/flutter/              # M2
├─ apps/apple/                # M3（Xcode 工程 + Swift Package 包装 xcframework）
├─ go/tailnet/                # M4
├─ tools/pcap/                # 抓包解析/回放工具（解密记录层，用于对照调试）
├─ tests/vectors/             # 协议测试向量（来自公开规范附录）
└─ docs/PLAN.md, docs/protocol-notes.md, docs/adr/
```

## 4. 里程碑与任务拆分
每个任务都有可验证的完成标准（DoD）。估时按 1 名熟悉 Rust 的工程师 + AI 辅助计算。

### M0 局域网出画面（Linux/Windows CLI）——约 2–3 周
目标：`prdesk connect mac.local -u 用户名`，在桌面窗口里看到 Mac 的虚拟显示器并能操作。

| # | 任务 | DoD |
|---|---|---|
| M0-1 | workspace 脚手架、CI（GitHub Actions：fmt/clippy/test，Linux+Windows+macOS） | CI 绿 |
| M0-2 | `pr-apple::handshake`：版本 `003.889`、安全类型协商 | 单测通过公开向量 |
| M0-3 | type 33 认证：RSA 公钥请求、RSA1 信封、SRP-6a（4096/g=5/SHA-512/PBKDF2）、M1/M2 校验、包装密钥 `SHA256(K)[0:16]` | 连真机返回 SecurityResult=0；SRP 向量单测 |
| M0-4 | 首次连接 RSA 公钥 TOFU 固定（存本地 known_hosts） | 换钥会告警 |
| M0-5 | ClientInit/ServerInit、明文前导（ViewerInfo、SetEncryption 1/2）、处理 `0x44f` 重新密钥 | 记录层向量单测 |
| M0-6 | 记录层：AES-128-CBC 持续上下文、SHA-1(seq‖明文) 完整性、序号、跨记录重组 | 收发 1000 条记录无校验失败 |
| M0-7 | `0x1d` SetDisplayConfiguration（固定尺寸版）+ SetEncodings + `0x09` AutoFBU | Mac 上出现虚拟显示器 |
| M0-8 | 元数据解析：`0x450` 光标缓存、`0x451` 布局（每次重新 arm）、`0x453/0x455/0x456` 容错 | 光标随 App 切换变形 |
| M0-9 | `0x1c` MediaStreamOptions offer（先只报 H.264 payload 123，tilesPerFrame=1），解析 message1/answer | Mac 开始往 5901 推 UDP |
| M0-10 | `pr-media`：SRTP AES-256-CM + HMAC-SHA1-80 解密、按 SSRC 维护 ROC、FU-A 重组、avcC 里取 SPS/PPS | 向量单测；导出 .h264 能用 ffplay 播放 |
| M0-11 | RTCP：RR、PLI/FIR 请求关键帧；每秒从 5900/5901 发包打开映射 | 丢包后 1 秒内恢复画面 |
| M0-12 | `pr-decode` FFmpeg 后端（ffmpeg-next，硬解优先）+ apps/cli 的 wgpu 窗口 | 1080p60 在窗口里流畅显示 |
| M0-13 | 输入：`0x17` 加密键鼠事件（AES-ECB，随重新密钥换钥）、滚轮、窗口坐标映射 | 能在 Mac 上打字、点击、滚动 |
| M0-14 | `tools/pcap`：读 pcap，用已知密码离线解密记录层，打印消息 | 调试期必备 |

**M0 验收**：Linux 和 Windows 各连一台 Apple 芯片 Mac，画面 1080p60、端到端延迟 < 80ms（局域网）、连续 30 分钟不断流。

### M1 Mac 体验完整（仍是 CLI）——约 3 周
| # | 任务 | DoD |
|---|---|---|
| M1-1 | HEVC 4:4:4 路径：4 SSRC 按 DONL 合流到单解码器、Apple RFC7798 变体（单 NAL/AP/FU 都带 DONL）、条带拼接 | 4K 画面无撕裂 |
| M1-2 | 能力探测：解码器不支持 4:4:4 时自动回退 H.264 | AMD 机器自动走 H.264 |
| M1-3 | 动态分辨率：完整动态描述符 `0x1d` → `0x451` → 重新 `0x1c` offer，切换 SSRC 组和参数集 | 拖动窗口 2 秒内跟随 |
| M1-4 | 音频：AAC-ELD-SBR 解码（FFmpeg 的 libfdk-aac 不可商用，优先找宽松许可的解码器或平台 API；桌面先用 FFmpeg 原生 aac 实测） + cpal 播放 + 音画同步 | 能听到 Mac 声音 |
| M1-5 | 剪贴板：`0x14 cmd=2` → `0x0b` 拉取 → `0x1f` zlib 解包；本地→远端用 `0x15/0x06` | 文本、图片双向 |
| M1-6 | 标准模式回退（Intel Mac / 无 UDP）：`0x3ea/0x3f3` Apple 编码或 zlib | Intel Mac 能看能操作 |
| M1-7 | 键盘：keysym 与 key code 两种模式、修饰键规则、输入法源同步 `0x1a` | 中文输入、快捷键正常 |
| M1-8 | 断线重连、心跳超时、会话结束清理按键状态 | 拔网线后自动恢复 |
| M1-9 | mDNS 发现 `_rfb._tcp` | `prdesk list` 列出局域网 Mac |

### M2 多协议 + Flutter 桌面/安卓——约 4–5 周
| # | 任务 | DoD |
|---|---|---|
| M2-1 | `pr-rdp`：IronRDP 接入 NLA、EGFX(H.264/AVC420)、动态分辨率、剪贴板、音频 | 连 Win11 专业版流畅 |
| M2-2 | `pr-vnc`：标准 RFB 3.8、VNC auth、VeNCrypt/TLS、RSA-AES、Tight/ZRLE | 连 wayvnc、TigerVNC、RealVNC |
| M2-3 | `pr-ssh`：终端（xterm 前端用 Flutter 的 xterm 包）、SFTP 文件浏览、SSH 隧道转发 VNC | 走隧道连 VNC |
| M2-4 | `pr-ffi`：flutter_rust_bridge 绑定；帧通过外部纹理（Windows D3D11 共享句柄 / Linux dmabuf 或 CPU / 安卓 SurfaceTexture）交给 Flutter | 无多余拷贝 |
| M2-5 | 安卓解码：MediaCodec（通过 JNI）；4:4:4 不支持时走 H.264 | 主流骁龙/天玑机型 1080p60 |
| M2-6 | Flutter UI：设备库（增删改、分组）、凭据存系统钥匙串、会话页、工具栏（修饰键、Esc、方向键、Fn） | 三端可用 |
| M2-7 | 触控交互：触控板模式/直触模式、双指滚动、捏合缩放、长按右键、虚拟键盘 | 手机上能流畅操作 Mac |
| M2-8 | 打包：Windows MSIX/安装包、Linux AppImage/deb、安卓 APK/AAB | CI 产出安装包 |

### M3 苹果端 + 高级功能——约 4 周
| # | 任务 | DoD |
|---|---|---|
| M3-1 | Rust 内核打 xcframework（iOS、iOS 模拟器、macOS），uniffi 生成 Swift 绑定 | Swift 能建会话 |
| M3-2 | SwiftUI App：设备库、会话、Metal 渲染、VideoToolbox HEVC 4:4:4 硬解 | iPad 4K 流畅 |
| M3-3 | iPhone/iPad 交互：触控板/直触、外接键鼠、Stage Manager、旋转时虚拟显示器跟随 | 体验对齐 Ferry |
| M3-4 | 文件传输（Mac 拖拽协议 + SFTP）、多显示器（两个虚拟显示器）、HDR | |
| M3-5 | iCloud 同步设备库（CloudKit）、Face ID 解锁凭据 | |
| M3-6 | 可选：RustDesk 协议客户端（覆盖 Windows 家庭版、Linux），自己按协议实现，不用 AGPL 代码 | |

### M4 异地组网（最后做）——约 2–3 周
| # | 任务 | DoD |
|---|---|---|
| M4-1 | `go/tailnet`：tsnet.Server 包装，导出 Dial(tcp) 和 ListenPacket(udp)，保留 UDP 报文边界；桌面 c-archive，移动端 gomobile | 单测 |
| M4-2 | `pr-net` 接入 tailnet：协议代码零改动，在 tailnet 虚拟地址上绑 5900/5901 | 异地连上 Mac 高性能模式 |
| M4-3 | 登录：Tailscale 官方 OAuth / Headscale 自定义 URL；设备列表 | |
| M4-4 | 自建 DERP：`derper --verify-clients`、UDP 3478 STUN、derpMap 配置文档 | 直连失败时可用 |
| M4-5 | 连接质量提示（直连/中继/延迟），中继时自动降码率或切标准模式 | |

总工期：约 15–18 周到全平台 1.0（M0 是关键路径，最先验证）。

## 5. 测试与调试策略
- **协议向量单测**：iShareScreen/zDesk 规范附录里的记录层、SRP、SRTP、`0x1d`、元数据向量全部写成单测（只用向量数据，不抄代码）。
- **真机集成测试**：一台 Apple 芯片 Mac（你的 Mac mini）作为固定测试被控端，开屏幕共享、建测试账号；CI 外的 `cargo test --features live` 手动跑。
- **抓包对照**：用 Mac 自带的「屏幕共享.app」连同一台 Mac 抓 pcap，与我们的客户端逐条对比（tools/pcap 解密）。
- **兼容矩阵**：macOS 14/15/26/27 × Apple 芯片/Intel；Win10/11 专业版；Ubuntu wayvnc；安卓 3 款机型。
- **性能指标**：首帧时间、端到端延迟（屏幕时钟拍照法）、帧率、丢包恢复时间、CPU/内存。

## 6. 风险与对策
| 风险 | 对策 |
|---|---|
| macOS 升级改协议 | 协议版本探测 + 回退标准模式；跟踪 zDesk/iShareScreen 更新 |
| AAC-ELD 解码的许可 | 苹果端用 AudioToolbox；安卓用 MediaCodec（多数支持 AAC-ELD）；桌面先评估 FFmpeg 原生解码，不用 libfdk-aac |
| HEVC 专利 | 只用系统/硬件解码器，不自带 HEVC 软解码器的商业分发需再评估 |
| 安卓 4:4:4 不支持 | 强制 H.264 路径 |
| GPL/AGPL 代码污染 | 只读文档；代码评审时检查来源 |
| 高性能模式需要直连 | M4 前只承诺局域网；M4 提供中继兜底 + 降级 |

## 7. 第一周具体执行
1. Day 1：建 workspace、CI、`apps/cli` 空壳；你的 Mac 打开「屏幕共享」并允许高性能模式，准备测试账号。
2. Day 2–3：M0-2、M0-3（握手 + SRP 认证），对真机拿到 SecurityResult=0。
3. Day 4：M0-5、M0-6（记录层），日志里打印解密后的服务端元数据。
4. Day 5：M0-7、M0-8，Mac 上出现虚拟显示器；写 tools/pcap 雏形。
