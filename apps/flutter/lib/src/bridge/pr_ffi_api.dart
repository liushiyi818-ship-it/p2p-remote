import 'dart:typed_data';

import 'package:crypto/crypto.dart';

import '../models/device.dart';
import '../models/p2p.dart';

export '../models/p2p.dart';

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

/// 与 Rust `pr_core::SessionEvent` 对齐的会话事件（连接进度、断开原因、远端剪贴板、主机证书与音频输出）。
sealed class SessionEvent {
  const SessionEvent();
}

final class SessionConnecting extends SessionEvent {
  const SessionConnecting();
}

final class SessionAuthenticating extends SessionEvent {
  const SessionAuthenticating();
}

final class SessionConnected extends SessionEvent {
  const SessionConnected({required this.width, required this.height});

  final int width;
  final int height;
}

final class SessionDisconnected extends SessionEvent {
  const SessionDisconnected(this.reason);

  final String reason;
}

final class SessionClipboardText extends SessionEvent {
  const SessionClipboardText(this.text);

  final String text;
}

/// 服务端主机证书/公钥（尚未固定/未通过系统信任），需走 TOFU 校验后以指纹重连。
final class SessionHostCertificate extends SessionEvent {
  const SessionHostCertificate({
    required this.certificateDer,
    required this.fingerprintSha256,
  });

  final List<int> certificateDer;
  final String fingerprintSha256;
}

/// 服务端音频输出解码后的交织 i16 PCM 帧。
final class SessionAudioPcm extends SessionEvent {
  const SessionAudioPcm({
    required this.sampleRate,
    required this.channels,
    required this.timestamp,
    required this.pcm,
  });

  final int sampleRate;
  final int channels;
  final int timestamp;
  final List<int> pcm;
}

/// 服务端调整音频输出音量（0..=65535）。
final class SessionAudioVolume extends SessionEvent {
  const SessionAudioVolume({required this.left, required this.right});

  final int left;
  final int right;
}

/// 服务端调整音频输出音调（16.16 定点数，0x10000 为原始音调）。
final class SessionAudioPitch extends SessionEvent {
  const SessionAudioPitch({required this.pitch});

  final int pitch;
}

/// 服务端关闭音频输出流。
final class SessionAudioClose extends SessionEvent {
  const SessionAudioClose();
}

/// 远端帧缓冲快照（RGBA8，每像素 4 字节 `R, G, B, A`，按行紧密排列）。
final class SessionFrame extends SessionEvent {
  const SessionFrame({
    required this.width,
    required this.height,
    required this.rgba,
  });

  final int width;
  final int height;
  final Uint8List rgba;
}

/// 相对当前帧缓冲的增量区域（RGBA8，每像素 4 字节 `R, G, B, A`，按行紧密排列）。
final class SessionFramePatch extends SessionEvent {
  const SessionFramePatch({
    required this.x,
    required this.y,
    required this.width,
    required this.height,
    required this.rgba,
  });

  final int x;
  final int y;
  final int width;
  final int height;
  final Uint8List rgba;
}

/// 服务端恢复系统默认指针（标准箭头）。
final class SessionPointerDefault extends SessionEvent {
  const SessionPointerDefault();
}

/// 服务端隐藏指针。
final class SessionPointerHidden extends SessionEvent {
  const SessionPointerHidden();
}

/// 服务端设置指针位置（桌面像素坐标）。
final class SessionPointerPosition extends SessionEvent {
  const SessionPointerPosition({required this.x, required this.y});

  final int x;
  final int y;
}

/// 服务端下发的指针位图（非预乘 RGBA8，按行紧密排列）。
final class SessionPointerBitmap extends SessionEvent {
  const SessionPointerBitmap({
    required this.width,
    required this.height,
    required this.hotspotX,
    required this.hotspotY,
    required this.rgba,
  });

  final int width;
  final int height;
  final int hotspotX;
  final int hotspotY;
  final Uint8List rgba;
}

/// 将增量区域 [patch] 合并进 `bufferWidth x bufferHeight` 的 RGBA8 帧缓冲。
/// 区域越界或数据长度不匹配时返回 `false` 且不修改 [buffer]。
bool applyFramePatch(
  Uint8List buffer,
  int bufferWidth,
  int bufferHeight,
  SessionFramePatch patch,
) {
  if (bufferWidth <= 0 || bufferHeight <= 0) return false;
  if (patch.x < 0 || patch.y < 0 || patch.width <= 0 || patch.height <= 0) {
    return false;
  }
  if (patch.x + patch.width > bufferWidth ||
      patch.y + patch.height > bufferHeight) {
    return false;
  }
  if (buffer.length != bufferWidth * bufferHeight * 4) return false;
  final rowBytes = patch.width * 4;
  if (patch.rgba.length != rowBytes * patch.height) return false;
  if (patch.x == 0 && patch.width == bufferWidth) {
    final start = patch.y * bufferWidth * 4;
    buffer.setRange(
      start,
      start + rowBytes * patch.height,
      patch.rgba,
      0,
    );
    return true;
  }
  for (var row = 0; row < patch.height; row++) {
    final dst = ((patch.y + row) * bufferWidth + patch.x) * 4;
    final src = row * rowBytes;
    buffer.setRange(dst, dst + rowBytes, patch.rgba, src);
  }
  return true;
}

/// 主机公钥 TOFU 校验结果，与 Rust `pr_ffi::FfiHostTrustResult` 对应。
class HostTrustCheck {
  const HostTrustCheck({
    required this.trusted,
    required this.isNewHost,
    required this.fingerprintSha256,
    this.previousFingerprintSha256,
  });

  final bool trusted;
  final bool isNewHost;
  final String fingerprintSha256;
  final String? previousFingerprintSha256;
}

/// 左右声道音量（0..=65535，与 Rust `pr_media::AudioVolume` / RDPSND `SNDVOL` 对齐）。
class AudioVolumeLevel {
  const AudioVolumeLevel({required this.left, required this.right});

  static const full = AudioVolumeLevel(left: 65535, right: 65535);

  final int left;
  final int right;

  void validate() {
    if (left < 0 || left > 65535) {
      throw RangeError.range(left, 0, 65535, 'left');
    }
    if (right < 0 || right > 65535) {
      throw RangeError.range(right, 0, 65535, 'right');
    }
  }
}

/// 音频输出播放器句柄：与 Rust `pr_ffi::FfiAudioPlayer` 对应。
abstract class AudioPlayerHandle {
  Future<void> writePcm({
    required int sampleRate,
    required int channels,
    required int timestamp,
    required List<int> pcm,
  });
  Future<void> setVolume(AudioVolumeLevel volume);
  Future<AudioVolumeLevel> volume();

  /// 记录服务端请求的输出音调（16.16 定点数，0x10000 为原始音调）。
  Future<void> setPitch(int pitch);
  Future<int> pitch();
  Future<void> flush();

  /// 释放底层输出设备；返回是否确实关闭了一个打开的播放器。
  Future<bool> close();
}

/// P2P 隧道句柄：与 Rust `pr_ffi::FfiP2pTunnel` 对应。
abstract class P2pTunnelHandle {
  Future<P2pTunnelState> currentState();
  Future<bool> stop();
}

/// 与 Rust `crates/pr-ffi` 契约对齐的 Dart 抽象桥接层。
/// 真实 Rust 调用由 `FrbPrFfiBridge`（frb_pr_ffi_bridge.dart）通过生成绑定实现；
/// 本文件保留抽象契约与离线 UI 联调 Mock。
abstract class PrFfiBridge {
  Future<List<DiscoveredDevice>> discoverLanDevices({int timeoutMs = 1500});

  /// 读取持久化设备库；返回 `null` 表示尚未保存过设备库。
  Future<List<RemoteDevice>?> loadDevices();

  /// 覆盖保存设备库（仅保存非凭据配置）。
  Future<void> saveDevices(List<RemoteDevice> devices);

  /// 校验远端主机公钥指纹（只读，不修改 known_hosts）。
  Future<HostTrustCheck> verifyHostKey({
    required String host,
    required int port,
    required List<int> publicKeyDer,
  });

  /// 用户确认后写入/替换主机公钥指纹并持久化。
  Future<HostTrustCheck> trustHostKey({
    required String host,
    required int port,
    required List<int> publicKeyDer,
  });

  /// 当前平台音频输出后端名称（`"wasapi"` / `"audiotrack"` / `"unsupported"` / Mock `"mock"`）。
  Future<String> audioBackendName();

  /// 打开当前平台默认音频输出设备。
  Future<AudioPlayerHandle> openAudioPlayer();

  /// 创建会话。RDP/VNC 会话会立即启动后台真实协议传输：
  /// [password] 仅驻留内存（不落盘/不记录），为 `null` 时由 Rust 读取对应环境变量；
  /// [tlsCertSha256Pins] 为用户确认后的主机 TLS 证书 SHA-256 固定指纹（可选）。
  Future<int> createSession(
    RemoteDevice device, {
    String? password,
    List<String> tlsCertSha256Pins = const [],
  });

  /// 弹出并清空 Rust `SessionManager` 缓存的会话事件（连接/认证/断开/剪贴板）。
  Future<List<SessionEvent>> drainSessionEvents(int sessionId);

  Future<P2pTunnelHandle> startP2pHost(P2pHostConfig config);
  Future<P2pTunnelHandle> startP2pGuest(P2pGuestConfig config);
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

  /// 发送本地剪贴板文本到远端（RDP CLIPRDR / VNC ClientCutText）。
  Future<void> sendClipboardText(int sessionId, String text);
  Future<void> closeSession(int sessionId);
}

/// 离线 UI 联调 Mock（无 Rust 动态库时也可完整跑通设备库、发现与会话交互）。
class MockPrFfiBridge implements PrFfiBridge {
  int _nextId = 1;
  int _nextP2pPort = 13389;
  final Map<int, SessionSnapshot> _sessions = {};
  final Map<int, List<SessionEvent>> _sessionEvents = {};
  List<RemoteDevice>? _savedDevices;
  final Map<String, String> _knownHosts = {};

  /// 测试辅助：记录每次 `createSession` 传入的 TLS 指纹列表。
  final List<List<String>> createdSessionPins = [];

  /// 测试辅助：记录通过 [openAudioPlayer] 打开的 Mock 音频播放器。
  final List<MockAudioPlayer> openedAudioPlayers = [];

  /// 测试辅助：记录 `sendKey` 转发的按键事件。
  final List<({int sessionId, int keysym, bool pressed})> sentKeys = [];

  /// 测试辅助：记录 `sendScroll` 转发的滚轮事件。
  final List<({int sessionId, int dx, int dy})> sentScrolls = [];

  /// 测试辅助：记录 `sendClipboardText` 转发的剪贴板文本。
  final List<({int sessionId, String text})> sentClipboardTexts = [];

  @override
  Future<List<DiscoveredDevice>> discoverLanDevices(
      {int timeoutMs = 1500}) async {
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
  Future<List<RemoteDevice>?> loadDevices() async => _savedDevices == null
      ? null
      : List<RemoteDevice>.unmodifiable(_savedDevices!);

  @override
  Future<void> saveDevices(List<RemoteDevice> devices) async {
    _savedDevices = List<RemoteDevice>.of(devices);
  }

  String _hostKeyId(String host, int port) =>
      '${host.trim().toLowerCase()}:$port';

  String _fingerprint(List<int> publicKeyDer) =>
      sha256.convert(publicKeyDer).toString();

  HostTrustCheck _checkHostKey(
    String host,
    int port,
    List<int> publicKeyDer,
  ) {
    final fingerprint = _fingerprint(publicKeyDer);
    final existing = _knownHosts[_hostKeyId(host, port)];
    if (existing == null) {
      return HostTrustCheck(
        trusted: false,
        isNewHost: true,
        fingerprintSha256: fingerprint,
      );
    }
    if (existing == fingerprint) {
      return HostTrustCheck(
        trusted: true,
        isNewHost: false,
        fingerprintSha256: fingerprint,
      );
    }
    return HostTrustCheck(
      trusted: false,
      isNewHost: false,
      fingerprintSha256: fingerprint,
      previousFingerprintSha256: existing,
    );
  }

  @override
  Future<HostTrustCheck> verifyHostKey({
    required String host,
    required int port,
    required List<int> publicKeyDer,
  }) async =>
      _checkHostKey(host, port, publicKeyDer);

  @override
  Future<HostTrustCheck> trustHostKey({
    required String host,
    required int port,
    required List<int> publicKeyDer,
  }) async {
    final previous = _checkHostKey(host, port, publicKeyDer);
    _knownHosts[_hostKeyId(host, port)] = previous.fingerprintSha256;
    return HostTrustCheck(
      trusted: true,
      isNewHost: previous.isNewHost,
      fingerprintSha256: previous.fingerprintSha256,
      previousFingerprintSha256: previous.previousFingerprintSha256,
    );
  }

  @override
  Future<String> audioBackendName() async => 'mock';

  @override
  Future<AudioPlayerHandle> openAudioPlayer() async {
    final player = MockAudioPlayer();
    openedAudioPlayers.add(player);
    return player;
  }

  @override
  Future<int> createSession(
    RemoteDevice device, {
    String? password,
    List<String> tlsCertSha256Pins = const [],
  }) async {
    createdSessionPins.add(List<String>.of(tlsCertSha256Pins));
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
    _sessionEvents[id] = [
      const SessionConnecting(),
      const SessionConnected(width: 1920, height: 1080),
    ];
    return id;
  }

  @override
  Future<List<SessionEvent>> drainSessionEvents(int sessionId) async {
    if (!_sessions.containsKey(sessionId)) {
      throw StateError('Unknown session_id=$sessionId');
    }
    final pending = _sessionEvents[sessionId] ?? const <SessionEvent>[];
    _sessionEvents[sessionId] = [];
    return List<SessionEvent>.of(pending);
  }

  /// 测试辅助：向 Mock 会话注入了待排空的事件（不在 [PrFfiBridge] 接口中）。
  void emitSessionEvent(int sessionId, SessionEvent event) {
    _require(sessionId);
    (_sessionEvents[sessionId] ??= []).add(event);
  }

  @override
  Future<P2pTunnelHandle> startP2pHost(P2pHostConfig config) async {
    if (config.server.trim().isEmpty ||
        config.room.trim().isEmpty ||
        config.token.isEmpty ||
        config.target.trim().isEmpty) {
      throw ArgumentError(
        'P2P host config requires non-empty server, room, token and target',
      );
    }
    final relay = config.forceRelay;
    return _MockP2pTunnelHandle(
      P2pTunnelState(
        active: true,
        path: relay ? TunnelPath.relay : TunnelPath.direct,
        room: config.room,
        peerAddr: relay ? null : '203.0.113.10:40000',
        targetAddr: config.target,
      ),
    );
  }

  @override
  Future<P2pTunnelHandle> startP2pGuest(P2pGuestConfig config) async {
    if (config.server.trim().isEmpty ||
        config.room.trim().isEmpty ||
        config.token.isEmpty ||
        config.listen.trim().isEmpty) {
      throw ArgumentError(
        'P2P guest config requires non-empty server, room, token and listen',
      );
    }
    final relay = config.forceRelay;
    return _MockP2pTunnelHandle(
      P2pTunnelState(
        active: true,
        path: relay ? TunnelPath.relay : TunnelPath.direct,
        room: config.room,
        peerAddr: relay ? null : '203.0.113.20:41000',
        localListenAddr: _mockListenAddr(config.listen),
      ),
    );
  }

  String _mockListenAddr(String listen) {
    final trimmed = listen.trim();
    final idx = trimmed.lastIndexOf(':');
    final port = idx < 0 ? null : int.tryParse(trimmed.substring(idx + 1));
    if (port == null || port < 0 || port > 65535) {
      throw ArgumentError.value(listen, 'listen', 'expected host:port');
    }
    if (port != 0) return trimmed;
    return '${trimmed.substring(0, idx + 1)}${_nextP2pPort++}';
  }

  @override
  Future<SessionSnapshot> attachExternalTexture(
      int sessionId, int textureId) async {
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
      _sessions.values.toList()
        ..sort((a, b) => a.sessionId.compareTo(b.sessionId));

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
  Future<void> sendScroll(int sessionId, int dx, int dy) async {
    sentScrolls.add((sessionId: sessionId, dx: dx, dy: dy));
  }

  @override
  Future<void> sendKey(
      int sessionId, int keysym, int keycode, bool pressed) async {
    sentKeys.add((sessionId: sessionId, keysym: keysym, pressed: pressed));
  }

  @override
  Future<void> sendClipboardText(int sessionId, String text) async {
    _require(sessionId);
    sentClipboardTexts.add((sessionId: sessionId, text: text));
  }

  @override
  Future<void> closeSession(int sessionId) async {
    _sessions.remove(sessionId);
    _sessionEvents.remove(sessionId);
  }

  SessionSnapshot _require(int sessionId) {
    final snap = _sessions[sessionId];
    if (snap == null) {
      throw StateError('Unknown session_id=$sessionId');
    }
    return snap;
  }
}

class MockAudioPlayer implements AudioPlayerHandle {
  AudioVolumeLevel _volume = AudioVolumeLevel.full;
  int _pitch = 0x10000;
  bool _closed = false;
  final List<List<int>> pcmWrites = [];
  final List<AudioVolumeLevel> volumeSets = [];
  final List<int> pitchSets = [];
  int flushCount = 0;

  bool get isClosed => _closed;

  @override
  Future<void> writePcm({
    required int sampleRate,
    required int channels,
    required int timestamp,
    required List<int> pcm,
  }) async {
    if (pcm.isEmpty) return;
    if (sampleRate <= 0 || channels <= 0) {
      throw ArgumentError(
        'invalid PCM frame format (sample rate/channels must be non-zero)',
      );
    }
    if (pcm.length % channels != 0) {
      throw ArgumentError(
        'PCM sample count ${pcm.length} is not divisible by $channels channels',
      );
    }
    if (pcm.any((sample) => sample < -32768 || sample > 32767)) {
      throw RangeError('PCM samples must fit in i16');
    }
    if (_closed) {
      throw StateError('audio player is closed');
    }
    pcmWrites.add(List<int>.of(pcm));
  }

  @override
  Future<void> setVolume(AudioVolumeLevel volume) async {
    volume.validate();
    _volume = volume;
    volumeSets.add(volume);
  }

  @override
  Future<AudioVolumeLevel> volume() async => _volume;

  @override
  Future<void> setPitch(int pitch) async {
    if (pitch < 0 || pitch > 0xFFFFFFFF) {
      throw RangeError.range(pitch, 0, 0xFFFFFFFF, 'pitch');
    }
    _pitch = pitch;
    pitchSets.add(pitch);
  }

  @override
  Future<int> pitch() async => _pitch;

  @override
  Future<void> flush() async {
    flushCount += 1;
  }

  @override
  Future<bool> close() async {
    if (_closed) return false;
    _closed = true;
    return true;
  }
}

class _MockP2pTunnelHandle implements P2pTunnelHandle {
  _MockP2pTunnelHandle(this._state);

  P2pTunnelState _state;

  @override
  Future<P2pTunnelState> currentState() async => _state;

  @override
  Future<bool> stop() async {
    if (!_state.active) return false;
    _state = _state.copyWith(active: false);
    return true;
  }
}
