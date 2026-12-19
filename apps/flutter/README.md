# apps/flutter（Android 控制端客户端）

p2p-remote 的 Flutter 控制端客户端，仅面向 **Android 控制端** 交付，通过 `flutter_rust_bridge` 2.13.0 接入 `crates/pr-ffi`。Windows 作为零安装被控端，不需要安装控制端客户端；`windows/` 目录仅保留为本机开发/Widget/FFI 测试载体，不属于交付范围。

## 目录

- `lib/main.dart`：应用入口；启动时初始化 `FrbPrFfiBridge` 加载 `pr_ffi` 动态库，失败时展示加载错误页。
- `lib/src/bridge/pr_ffi_api.dart`：`PrFfiBridge` 抽象契约与离线 `MockPrFfiBridge`（Widget 测试/无动态库联调）。
- `lib/src/bridge/frb_pr_ffi_bridge.dart`：真实 FRB 桥接（`SessionManager` 会话创建可传内存态密码与 `tlsCertSha256Pins`、`drainSessionEvents` 事件映射含 `HostCertificate`/`AudioPcm`/`AudioVolume`/`AudioPitch`/`AudioClose`、`InputEvent`、`DeviceStore` 设备库持久化、TOFU `KnownHostsStore` 校验/固定、P2P 隧道、`FfiAudioPlayer` 音频播放、`FfiError`）。
- `lib/src/bridge/generated/`：FRB 生成的 Dart 绑定与 freezed 模型。
- `lib/src/ui/`：设备库（启动时从 `DeviceStore` 恢复，添加/扫描/删除后自动保存）、远程会话（连接前凭据/TLS 指纹对话框，仅驻留内存；轮询 `drainSessionEvents` 与 `listSnapshots` 显示连接状态、断开原因与桌面尺寸；收到 `HostCertificate` 时经 `verifyAndConfirmHostTrust` 弹窗确认后以确认指纹重连、拒绝则断开；收到 `AudioPcm`/`AudioVolume`/`AudioPitch`/`AudioClose` 时依次写入 `AudioPlayerHandle`，销毁时关闭）、P2P 连接、SSH 终端占位、设置页与 TOFU 弹窗。
- `test/`：Mock/Widget 单测与真实 Rust FFI 集成测试（动态库不存在时自动跳过）。
- `windows/runner/CMakeLists.txt`：仅本机测试载体；Windows 构建时自动执行 `cargo build --release -p pr-ffi` 并复制 `pr_ffi.dll`，不用于交付 Windows 客户端。

## 构建与运行

### Android（交付目标）

前置：Android SDK/NDK 与 `cargo-ndk`。将 `libpr_ffi.so` 生成到 `android/app/src/main/jniLibs/<abi>/`：

```bash
cargo ndk -t arm64-v8a -t x86_64 -o apps/flutter/android/app/src/main/jniLibs build --release -p pr-ffi
cd apps/flutter
flutter pub get
flutter run -d <device>
```

Android 侧 `MainActivity.onCreate` 已调用 native 方法 `prdeskAndroidBindJniEnv`（Rust 导出 `Java_com_example_p2p_1remote_1flutter_MainActivity_prdeskAndroidBindJniEnv`）注册 `JNIEnv*`/`JavaVM*`，供 `AudioTrack` 使用；若修改包名或类名需同步更新该 JNI 符号。仍需接入 MediaCodec 硬解，当前尚未实机验证。

### 本机测试载体（非交付）

`windows/` 目录仅用于开发机运行 `flutter test` / Rust FFI 集成测试（`flutter test` 使用工作区 `target/release/pr_ffi.dll`，可用 `cargo build --release -p pr-ffi` 生成）；不需要构建 Windows 客户端，也不属于产品交付物。

- 运行期动态库查找顺序：`PR_FFI_LIBRARY_PATH` 环境变量 → 可执行文件同目录 → 工作区 `target/release` → 系统搜索路径。
- 设备库默认持久化到 `path_provider` 的应用支持目录下 `devices.json`（仅非凭据配置，Rust `DeviceStore` 读写）；主机公钥指纹保存在同目录 `known_hosts.json`（Rust `KnownHostsStore` 读写）。`FrbPrFfiBridge.initialize(deviceStorePath: ..., knownHostsPath: ...)` 可覆盖路径供测试使用。

## 已生成的 flutter_rust_bridge 绑定

生成物包括：

- `../../crates/pr-ffi/src/frb_generated.rs`：Rust 侧 wire 代码（入口为 `../../crates/pr-ffi/src/lib.rs` 的 `mod frb_generated;`）
- `lib/src/bridge/generated/*.dart` 与 `third_party/`：Dart 侧 API 与编解码（含 freezed 模型：`InputEvent`/`SessionEvent`/`FfiError` 等）
- `windows/runner/frb_generated.h`：Windows C 头文件（`wire_cst_*` 结构体与 `frbgen_p2p_remote_flutter_*` 函数声明）

覆盖的 FFI 出口：`discover_lan_devices`、`SessionManager`、`DeviceStore`（opaque 句柄：`newInstance`/`loadFromPath`/`saveToPath`/`listDevices`/`filterByProtocol`/`upsert`/`remove`）、`KnownHostsStore`、`verify_host_key_tofu`、`trust_host_key_tofu`、`encode_input_for_protocol`、`audio_backend_name`、`FfiAudioPlayer`、`prdesk_android_bind_jni_env`，以及 P2P 的 `start_p2p_host`/`start_p2p_guest`/`FfiP2pTunnel::{state,stop}` 与 JSON 辅助函数。

### 重新生成

Rust FFI 签名变化后，在本目录执行：

```bash
flutter_rust_bridge_codegen generate
```

- `flutter_rust_bridge.yaml` 中 `rust_preamble: "use std::result::Result;"` 用于抑制 `pr_core::Result` glob 导入对 `std::result::Result` 的遮蔽；`rust_input` 使用带连字符的 Cargo 包名 `pr-core`。
- 跨语言错误类型由 `crates/pr-ffi/src/ffi_error.rs` 的 `FfiError`（`FfiResult<T>`）承载；Rust 内核内部仍使用 `pr_core::CoreError`。
- codegen 结束时自动调用 `build_runner` 生成 freezed 文件；在非 ASCII 路径环境（如 Windows 中文用户名/项目路径）AOT 构建可能失败，此时可手动使用 JIT（临时目录使用 ASCII 路径）：

```bash
export TEMP=E:/tmp TMP=E:/tmp
dart run build_runner build --force-jit \
  --build-filter='package:p2p_remote_flutter/src/bridge/generated/**.freezed.dart'
```

## 验证

```bash
flutter analyze
flutter test
```

当前已通过：`flutter analyze` 无 error（仅生成代码/Flutter 3.50 弃用提示）；`flutter test` 21/21 通过（20 个 Mock/Widget 测试 + 1 个真实 Rust FFI 集成测试，覆盖 `SessionManager` 真实 RDP/VNC 传输事件（不可达端口返回 `Disconnected`）、内存态密码/证书指纹透传、`SessionPage` 凭据对话框、状态轮询与音频事件播放/销毁关闭、`SessionEvent::Frame` 全帧与 `SessionEvent::FramePatch` 增量区域合并后经 `decodeImageFromPixels` 解码为 `RawImage` 渲染、硬件键盘转发（含 Ctrl+C 逻辑键标签兜底）、滚轮转发与“发送文本”输入法对话框（RDP unicode keysym）、`keysym` 映射辅助函数、剪贴板同步（远端文本写入本机剪贴板、本地剪贴板经 `sendClipboardText` 发送到远端、空剪贴板提示）、主机证书 TOFU 确认后携带固定指纹重连与拒绝断开、P2P 错误透传、`DeviceStore` 持久化、TOFU `known_hosts` 校验/固定/轮换、音频后端查询与音频播放器契约生命周期；需先构建 `target/release/pr_ffi.dll`，否则自动跳过）。Rust 侧真实传输回环测试位于 `crates/pr-ffi/tests/transport_live.rs`（手写 RFB 3.8 服务端，含 VNC RSA-AES 主机公钥与 VeNCrypt TLS 证书未固定时的 `HostCertificate` TOFU 探测、指纹不匹配拒绝与确认后带引脚重连）与 `rdp_transport_live.rs`（进程内 ironrdp-server TLS+NLA，含未固定指纹时的 `HostCertificate` TOFU 探测与确认后带引脚重连）。若 Flutter SDK 位于非 ASCII 路径，`flutter test` 的 impellerc 着色器编译可能因路径编码失败，可将 SDK 通过目录联接挂到 ASCII 路径后再运行。
