import '../models/device.dart';

/// 与 Rust `crates/pr-ffi::SessionSnapshot` 契约对齐的 Dart 快照对象。
class SessionSnapshot {
  const SessionSnapshot({
    required this.sessionId,
    required this.host,
    required this.protocol,
    required this.h264Only,
    required this.width,
    required this.height,
    required this.connected,
    this.textureId,
  });

  final int sessionId;
  final String host;
  final ProtocolKind protocol;
  final bool h264Only;
  final int width;
  final int height;
  final bool connected;
  final int? textureId;

  SessionSnapshot copyWith({
    int? width,
    int? height,
    bool? connected,
    int? textureId,
    bool clearTexture = false,
  }) =>
      SessionSnapshot(
        sessionId: sessionId,
        host: host,
        protocol: protocol,
        h264Only: h264Only,
        width: width ?? this.width,
        height: height ?? this.height,
        connected: connected ?? this.connected,
        textureId: clearTexture ? null : (textureId ?? this.textureId),
      );
}

/// 与 Rust `crates/pr-ffi` 契约对齐的 Dart 抽象桥接层。
/// 接入 `flutter_rust_bridge` 后由代码生成器实现真实 Rust 调用。
abstract class PrFfiBridge {
  Future<List<DiscoveredDevice>> discoverLanDevices({int timeoutMs = 1500});
  Future<int> createSession(RemoteDevice device);
  Future<SessionSnapshot> attachExternalTexture(int sessionId, int textureId);
  Future<void> detachExternalTexture(int sessionId);
  Future<SessionSnapshot> updateDisplay(
    int sessionId,
    int width,
    int height,
    int refreshHz,
  );
  Future<List<SessionSnapshot>> listSnapshots();
  Future<void> sendPointerMove(int sessionId, int x, int y);
  Future<void> sendPointerButton(
    int sessionId,
    int button,
    bool pressed,
    int x,
    int y,
  );
  Future<void> sendScroll(int sessionId, int dx, int dy);
  Future<void> sendKey(int sessionId, int keysym, int keycode, bool pressed);
  Future<void> closeSession(int sessionId);
}

/// 离线 UI 联调 Mock（无 Rust 动态库时也可完整跑通设备库、发现与会话交互）。
class MockPrFfiBridge implements PrFfiBridge {
  int _nextId = 1;
  final Map<int, SessionSnapshot> _sessions = {};

  @override
  Future<List<DiscoveredDevice>> discoverLanDevices({int timeoutMs = 1500}) async {
    await Future<void>.delayed(const Duration(milliseconds: 250));
    return const [
      DiscoveredDevice(
        instanceName: 'Studio Mac mini',
        hostname: 'mac-mini.local',
        port: 5900,
        protocol: ProtocolKind.appleScreenSharing,
      ),
      DiscoveredDevice(
        instanceName: 'Office Win11',
        hostname: 'office-win11.local',
        port: 3389,
        protocol: ProtocolKind.rdp,
      ),
    ];
  }

  @override
  Future<int> createSession(RemoteDevice device) async {
    final id = _nextId++;
    _sessions[id] = SessionSnapshot(
      sessionId: id,
      host: device.host,
      protocol: device.protocol,
      h264Only: device.h264Only,
      width: 1920,
      height: 1080,
      connected: true,
    );
    return id;
  }

  @override
  Future<SessionSnapshot> attachExternalTexture(int sessionId, int textureId) async {
    final current = _require(sessionId);
    final updated = current.copyWith(textureId: textureId, connected: true);
    _sessions[sessionId] = updated;
    return updated;
  }

  @override
  Future<void> detachExternalTexture(int sessionId) async {
    final current = _sessions[sessionId];
    if (current != null) {
      _sessions[sessionId] = current.copyWith(clearTexture: true);
    }
  }

  @override
  Future<SessionSnapshot> updateDisplay(
    int sessionId,
    int width,
    int height,
    int refreshHz,
  ) async {
    final current = _require(sessionId);
    final updated = current.copyWith(width: width, height: height);
    _sessions[sessionId] = updated;
    return updated;
  }

  @override
  Future<List<SessionSnapshot>> listSnapshots() async =>
      _sessions.values.toList()..sort((a, b) => a.sessionId.compareTo(b.sessionId));

  @override
  Future<void> sendPointerMove(int sessionId, int x, int y) async {}

  @override
  Future<void> sendPointerButton(
    int sessionId,
    int button,
    bool pressed,
    int x,
    int y,
  ) async {}

  @override
  Future<void> sendScroll(int sessionId, int dx, int dy) async {}

  @override
  Future<void> sendKey(int sessionId, int keysym, int keycode, bool pressed) async {}

  @override
  Future<void> closeSession(int sessionId) async {
    _sessions.remove(sessionId);
  }

  SessionSnapshot _require(int sessionId) {
    final snap = _sessions[sessionId];
    if (snap == null) {
      throw StateError('Unknown session_id=$sessionId');
    }
    return snap;
  }
}
