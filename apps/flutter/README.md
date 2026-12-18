# apps/flutter（Windows & Android 客户端）

M2 阶段创建正式 Flutter 工程（`windows`、`android` 平台），通过 `flutter_rust_bridge` 接入 `crates/pr-ffi`。

重点规划：
- P2P 远程连接页（控制端加入房间并转发本地端口 / 被控端暴露本机 RDP 3389）与 `PrFfiBridge` 契约
- Windows：D3D11 共享句柄外部纹理 + D3D11VA 硬解
- Android：`SurfaceTexture` 外部纹理 + `MediaCodec` 硬解（4:4:4 不支持时强制回退 H.264）
- 触控板 / 直触模式、双指滚动、捏合缩放、虚拟键盘与工具栏
