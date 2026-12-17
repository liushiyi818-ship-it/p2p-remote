import '../models/device.dart';

/// 与 Rust `crates/pr-ffi` 契约对齐的 Dart 接口占位。
/// M2-4 接入 `flutter_rust_bridge` 后将由代码生成器自动替换实现体。
class SessionSnapshot {
  const SessionSnapshot({
    required this.sessionId,
    required this.host,
    required this.protocol,
    required this.h264Only,
    required this.connected,
    this.textureId,
  });

  final int sessionId;
  final String host;
  final ProtocolKind protocol;
  final bool h264Only;
  final bool connected;
  final int? textureId;
}

abstract class PrFfiBridge {
  Future<int> createSession(RemoteDevice device);
  Future<SessionSnapshot> attachExternalTexture(int sessionId, int textureId);
  Future<void> sendPointerMove(int sessionId, int x, int y);
  Future<void> sendPointerButton(int sessionId, int button, bool pressed, int x, int y);
  Future<void> sendScroll(int sessionId, int dx, int dy);
  Future<void> sendKey(int sessionId, int keysym, int keycode, bool pressed);
  Future<void> closeSession(int sessionId);
}

/// 离线 UI 联调 Mock（无 Rust 动态库时也可跑通设备库与会话页交互）。
class MockPrFfiBridge implements PrFfiBridge {
  int _nextId = 1;

  @override
  Future<int> createSession(RemoteDevice device) async => _nextId++;

  @override
  Future<SessionSnapshot> attachExternalTexture(int sessionId, int textureId) async {
    return SessionSnapshot(
      sessionId: sessionId,
      host: 'mock.local',
      protocol: ProtocolKind.appleScreenSharing,
      h264Only: true,
      connected: true,
      textureId: textureId,
    );
  }

  @override
  Future<void> sendPointerMove(int sessionId, int x, int y) async {}

  @override
  Future<void> sendPointerButton(int sessionId, int button, bool pressed, int x, int y) async {}

  @override
  Future<void> sendScroll(int sessionId, int dx, int dy) async {}

  @override
  Future<void> sendKey(int sessionId, int keysym, int keycode, bool pressed) async {}

  @override
  Future<void> closeSession(int sessionId) async {}
}
