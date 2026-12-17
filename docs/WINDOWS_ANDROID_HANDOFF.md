# Windows & Android 交接与联调清单

> 本仓库分工：**我们负责共享 Rust 内核 + Windows & Android 客户端（`apps/flutter`）**；macOS / iOS 由协作团队在 `apps/apple/` 对接 `crates/pr-ffi`。

## 1. 本地验证命令（Linux / Windows）

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## 2. 局域网 Mac 真机联调步骤

1. 在测试 Mac 上打开「系统设置 → 通用 → 共享 → 屏幕共享」，准备测试账号。
2. 先运行握手探测：
   ```bash
   cargo run -p prdesk -- connect <mac-ip-or-host> -u <username> --h264-only
   ```
3. 如需抓包对照解密记录层（核实 `0x1c` / `0x1d` / `0x450`–`0x456` 线缆字节序）：
   ```bash
   cargo run -p pr-pcap -- capture.pcap --port 5900 --key-hex <32hex> --iv-hex <32hex>
   ```

## 3. 补齐 Windows & Android Flutter 原生工程

在安装了 Flutter SDK（Windows 需 Visual Studio C++ 工作负载；Android 需 NDK）的机器上：

```bash
cd apps/flutter
flutter create --platforms=windows,android .
flutter pub get
```

随后按以下顺序接入原生能力：
- **Windows**：将 `crates/pr-decode/src/windows.rs` 接到 D3D11VA / MediaFoundation 或 FFmpeg，经 `TextureRegistrar` 注册共享纹理句柄（`ExternalTextureHandle::D3d11SharedHandle`）。
- **Android**：将 `crates/pr-decode/src/android.rs` 经 JNI 接到 `MediaCodec`（默认 H.264 4:2:0 / payload 123），直出 `SurfaceTexture`（`ExternalTextureHandle::AndroidSurfaceTexture`）。
- **FFI 绑定**：使用 `flutter_rust_bridge` 替换 `apps/flutter/lib/src/bridge/pr_ffi_api.dart` 中的 `MockPrFfiBridge`。

## 4. 待接入真实第三方协议库（M2）
- `crates/pr-rdp`：接入 IronRDP（Apache-2.0）
- `crates/pr-vnc`：接入标准 RFB 3.8 解码与 VeNCrypt/TLS
- `crates/pr-ssh`：接入 `russh` + `russh-sftp`
- `crates/pr-discovery`：接入纯 Rust mDNS 扫描任务（驱动 `DiscoveryCache`）
