# Android 原生集成说明（M2-5）

- 目标后端：`crates/pr-decode::android::MediaCodecDecoder`（通过 JNI 调用 `android.media.MediaCodec`）。
- 零拷贝渲染路径：通过 Flutter `TextureRegistry.createSurfaceTexture()` 创建 `SurfaceTexture`，将其 `texture_id` 经 `ExternalTextureHandle::AndroidSurfaceTexture` 传回 Rust 内核与 JNI 解码器。
- 兼容性：多数骁龙/天玑机型不支持 HEVC 4:4:4 硬解，默认强制 H.264 4:2:0（payload 123、`low_latency=true`）。
- 后续在安装了 Flutter SDK + Android NDK 的机器上执行 `flutter create --platforms=android .` 补齐 Gradle 工程与 JNI 插件。
