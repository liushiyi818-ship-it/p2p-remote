# Windows 原生集成说明（M2-4）

- 目标后端：`crates/pr-decode::windows::D3d11Decoder`（D3D11VA / MediaFoundation 或 FFmpeg）。
- 零拷贝渲染路径：解码帧输出 DXGI/D3D11 共享纹理句柄（`ExternalTextureHandle::D3d11SharedHandle`），通过 Flutter Windows `TextureRegistrar` 注册为外部纹理。
- 兼容性：AMD 与部分核显默认禁用 `hevc_444`，回退 H.264 4:2:0。
- 后续在安装了 Flutter SDK 的 Windows 机器上执行 `flutter create --platforms=windows .` 补齐 `runner/` 与 CMake 脚手架。
