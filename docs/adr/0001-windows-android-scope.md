# ADR 0001：仓库分工边界（Windows/Android vs macOS/iOS）

- **状态**：已接受（2026-12-17）
- **背景**：按 `PLAN.md` 推进跨平台客户端开发，其中 Windows 与 Android 由本团队负责，macOS 与 iOS/iPadOS 由另一团队负责。
- **决定**：
  1. 共享 Rust 内核（`crates/pr-*`）保持完全平台无关，通过 trait 抽象网络（`pr-net`）和视频解码（`pr-decode`）。
  2. `crates/pr-ffi` 作为唯一跨语言契约边界：
     - Windows / Android 使用 `flutter_rust_bridge`（Dart），视频帧通过 D3D11 共享纹理 / Android `SurfaceTexture` 零拷贝交付。
     - macOS / iOS 使用 `uniffi`（Swift），由 Apple 团队维护 `apps/apple/`。
  3. 解码器策略：Windows 优先 D3D11VA/FFmpeg，Android 使用 MediaCodec（默认 H.264 4:2:0，避免 4:4:4 硬解兼容问题）。
  4. CI 默认覆盖 `ubuntu-latest` 与 `windows-latest`；Apple 端构建流由 Apple 团队补充。

## 修订（2026-12-19）

当前产品范围收敛为 **Windows（被控端，零安装，使用系统自带 RDP 服务）+ Android（控制端）**。`apps/flutter` 仅交付 Android 控制端客户端，不开发/交付 Windows 控制端客户端，也不规划 D3D11 客户端纹理任务；`apps/flutter/windows/` 仅作为开发机上的本机测试载体。视频解码平台层聚焦 Android `MediaCodec` + `SurfaceTexture`。共享 Rust 内核与 `crates/pr-ffi` 契约边界不变。
