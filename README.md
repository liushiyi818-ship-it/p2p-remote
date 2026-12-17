# p2p-remote

「被控端零安装」跨平台远程桌面客户端（局域网优先，异地组网 tsnet + 自建 DERP 放 M4）。

## 分工范围

- **本仓库当前负责（我们）**：
  - 共享 Rust 内核：`crates/pr-*`（协议、媒体、网络、解码抽象、FFI）
  - 调试工具：`apps/cli`（`prdesk`）、`tools/pcap`
  - **Windows & Android 客户端**：`apps/flutter`（Windows D3D11VA/共享纹理 + Android MediaCodec/SurfaceTexture）
- **协作团队负责（他人）**：
  - **macOS & iOS/iPadOS 客户端**：`apps/apple`（SwiftUI + Metal + VideoToolbox + AudioToolbox），通过 `crates/pr-ffi` 接入同一套 Rust 内核。

## 目录结构

```
p2p-remote/
├─ Cargo.toml
├─ crates/
│  ├─ pr-core/        # 会话管理、统一事件/帧模型、配置
│  ├─ pr-apple/       # RFB 003.889：认证、记录层、虚拟显示器、输入、剪贴板
│  ├─ pr-media/       # SRTP/SRTCP、RTP 重组、RTCP 反馈、音频抽象
│  ├─ pr-vnc/         # RFB 3.8 标准：VNC auth / VeNCrypt / RSA-AES / Tight / ZRLE
│  ├─ pr-rdp/         # IronRDP 封装（NLA/CredSSP、EGFX H.264、剪贴板、动态分辨率）
│  ├─ pr-ssh/         # russh 终端 + SFTP
│  ├─ pr-decode/      # 解码 trait + 平台实现（Windows D3D11VA / Android MediaCodec / FFmpeg）
│  ├─ pr-net/         # 网络抽象：直连 TCP/UDP；M4 接 tsnet
│  ├─ pr-discovery/   # mDNS/Bonjour（_rfb._tcp、_rdp._tcp）
│  └─ pr-ffi/         # FFI 出口（flutter_rust_bridge 供 Windows/Android；uniffi 供 Apple 团队）
├─ apps/
│  ├─ cli/            # prdesk 命令行 + 调试入口（M0 主力测试工具）
│  ├─ flutter/        # Windows / Android 客户端（M2）
│  └─ apple/          # macOS / iOS 客户端占位（由 Apple 团队维护）
├─ go/tailnet/        # M4：tsnet 包装
├─ tools/pcap/        # 抓包解析/回放工具（解密记录层）
├─ tests/vectors/     # 协议测试向量
└─ docs/              # PLAN.md、protocol-notes.md、ADR
```

## 当前里程碑

- **M0（局域网出画面）**：正在执行 `M0-1` workspace 脚手架与 CI。
- 下一步：`M0-2`（`pr-apple::handshake`）→ `M0-3`（type 33 RSA1 + SRP-6a 认证）。
