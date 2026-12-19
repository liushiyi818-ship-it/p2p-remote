import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:path_provider/path_provider.dart';

import '../models/device.dart';
import 'generated/device_store.dart' as frb_store;
import 'generated/frb_generated.dart';
import 'generated/lib.dart' as frb;
import 'generated/p2p.dart' as frb_p2p;
import 'generated/third_party/pr_core.dart' as frb_core;
import 'pr_ffi_api.dart';

/// 基于 `flutter_rust_bridge` 生成绑定的真实 [PrFfiBridge] 实现。
class FrbPrFfiBridge implements PrFfiBridge {
  FrbPrFfiBridge._(
    this._sessions, {
    String? deviceStorePath,
    String? knownHostsPath,
  })  : _deviceStorePathOverride = deviceStorePath,
        _knownHostsPathOverride = knownHostsPath;

  final frb.SessionManager _sessions;
  final String? _deviceStorePathOverride;
  final String? _knownHostsPathOverride;
  Future<String>? _deviceStorePathFuture;
  Future<String>? _knownHostsPathFuture;

  /// 加载 `pr_ffi` 动态库并初始化 [SessionManager]。
  ///
  /// Windows 测试/调试默认从工作区 `target/release` 查找 `pr_ffi.dll`，
  /// 安装包运行时从可执行文件同目录加载；也可通过环境变量
  /// `PR_FFI_LIBRARY_PATH` 指定路径。
  static Future<FrbPrFfiBridge> initialize({
    ExternalLibrary? externalLibrary,
    String? deviceStorePath,
    String? knownHostsPath,
  }) async {
    await RustLib.init(externalLibrary: externalLibrary ?? _openLibrary());
    final sessions = await frb.SessionManager.newInstance();
    return FrbPrFfiBridge._(
      sessions,
      deviceStorePath: deviceStorePath,
      knownHostsPath: knownHostsPath,
    );
  }

  Future<String> _deviceStorePath() {
    final override = _deviceStorePathOverride;
    if (override != null) return Future<String>.value(override);
    return _deviceStorePathFuture ??= () async {
      final dir = await getApplicationSupportDirectory();
      return [dir.path, 'devices.json'].join(Platform.pathSeparator);
    }();
  }

  Future<String> _knownHostsPath() {
    final override = _knownHostsPathOverride;
    if (override != null) return Future<String>.value(override);
    return _knownHostsPathFuture ??= () async {
      final dir = await getApplicationSupportDirectory();
      return [dir.path, 'known_hosts.json'].join(Platform.pathSeparator);
    }();
  }

  static ExternalLibrary _openLibrary() {
    if (Platform.isAndroid) {
      return ExternalLibrary.open('libpr_ffi.so');
    }

    final override = Platform.environment['PR_FFI_LIBRARY_PATH']?.trim();
    if (override != null && override.isNotEmpty) {
      return ExternalLibrary.open(override);
    }

    final fileName = Platform.isWindows
        ? 'pr_ffi.dll'
        : Platform.isMacOS
            ? 'libpr_ffi.dylib'
            : 'libpr_ffi.so';
    final sep = Platform.pathSeparator;
    final exeDir = File(Platform.resolvedExecutable).parent.path;
    final cwd = Directory.current.path;
    final candidates = <String>[
      [exeDir, fileName].join(sep),
      [cwd, '..', '..', 'target', 'release', fileName].join(sep),
      [cwd, '..', '..', 'crates', 'pr-ffi', 'target', 'release', fileName]
          .join(sep),
    ];
    for (final path in candidates) {
      if (File(path).existsSync()) {
        return ExternalLibrary.open(path);
      }
    }
    return ExternalLibrary.open(fileName);
  }

  @override
  Future<List<DiscoveredDevice>> discoverLanDevices(
      {int timeoutMs = 1500}) async {
    final found =
        await frb.discoverLanDevices(timeoutMs: BigInt.from(timeoutMs));
    return found
        .map(
          (item) => DiscoveredDevice(
            instanceName: item.instanceName,
            hostname: item.hostname,
            port: item.port,
            protocol: _fromGenProtocol(item.protocol),
          ),
        )
        .toList();
  }

  @override
  Future<List<RemoteDevice>?> loadDevices() async {
    final path = await _deviceStorePath();
    if (!await File(path).exists()) return null;
    final store = await frb_store.DeviceStore.loadFromPath(path: path);
    final profiles = await store.listDevices();
    return profiles
        .map(
          (profile) => RemoteDevice(
            id: profile.id,
            name: profile.name,
            host: profile.host,
            port: profile.port,
            protocol: _fromGenProtocol(profile.protocol),
            username: profile.username,
            group: profile.group,
            h264Only: profile.h264Only,
          ),
        )
        .toList();
  }

  @override
  Future<void> saveDevices(List<RemoteDevice> devices) async {
    final store = await frb_store.DeviceStore.newInstance();
    for (final device in devices) {
      await store.upsert(
        profile: frb_store.DeviceProfile(
          id: device.id,
          name: device.name,
          host: device.host,
          port: device.port,
          protocol: _toGenProtocol(device.protocol),
          username: device.username,
          group: device.group,
          h264Only: device.h264Only,
        ),
      );
    }
    await store.saveToPath(path: await _deviceStorePath());
  }

  @override
  Future<HostTrustCheck> verifyHostKey({
    required String host,
    required int port,
    required List<int> publicKeyDer,
  }) async {
    final store = await frb.knownHostsStoreLoad(path: await _knownHostsPath());
    final result = await frb.verifyHostKeyTofu(
      store: store,
      host: host,
      port: port,
      publicKeyDer: publicKeyDer,
    );
    return _mapHostTrust(result);
  }

  @override
  Future<HostTrustCheck> trustHostKey({
    required String host,
    required int port,
    required List<int> publicKeyDer,
  }) async {
    final path = await _knownHostsPath();
    final store = await frb.knownHostsStoreLoad(path: path);
    final result = await frb.trustHostKeyTofu(
      store: store,
      path: path,
      host: host,
      port: port,
      publicKeyDer: publicKeyDer,
    );
    return _mapHostTrust(result);
  }

  HostTrustCheck _mapHostTrust(frb.FfiHostTrustResult result) => HostTrustCheck(
        trusted: result.trusted,
        isNewHost: result.isNewHost,
        fingerprintSha256: result.fingerprintSha256,
        previousFingerprintSha256: result.previousFingerprintSha256,
      );

  @override
  Future<String> audioBackendName() => frb.audioBackendName();

  @override
  Future<AudioPlayerHandle> openAudioPlayer() async =>
      _FrbAudioPlayerHandle(await frb.FfiAudioPlayer.open());

  @override
  Future<int> createSession(
    RemoteDevice device, {
    String? password,
    List<String> tlsCertSha256Pins = const [],
  }) async {
    final config = frb.FfiConnectConfig(
      host: device.host,
      port: device.port,
      username: device.username,
      protocol: _toGenProtocol(device.protocol),
      h264Only: device.h264Only,
      width: 1920,
      height: 1080,
      refreshHz: 60,
      tlsCertSha256Pins: List<String>.of(tlsCertSha256Pins),
    );
    final id = await _sessions.createSession(
      config: config,
      password: password,
    );
    return id.toInt();
  }

  @override
  Future<List<SessionEvent>> drainSessionEvents(int sessionId) async {
    final events =
        await _sessions.drainEvents(sessionId: BigInt.from(sessionId));
    return events.map(_mapSessionEvent).toList();
  }

  SessionEvent _mapSessionEvent(frb_core.SessionEvent event) => switch (event) {
        frb_core.SessionEvent_Connecting() => const SessionConnecting(),
        frb_core.SessionEvent_Authenticating() => const SessionAuthenticating(),
        frb_core.SessionEvent_Connected(:final width, :final height) =>
          SessionConnected(width: width, height: height),
        frb_core.SessionEvent_Disconnected(:final reason) =>
          SessionDisconnected(reason),
        frb_core.SessionEvent_ClipboardText(:final field0) =>
          SessionClipboardText(field0),
        frb_core.SessionEvent_HostCertificate(
          :final certificateDer,
          :final fingerprintSha256
        ) =>
          SessionHostCertificate(
            certificateDer: certificateDer,
            fingerprintSha256: fingerprintSha256,
          ),
        frb_core.SessionEvent_AudioPcm(
          :final sampleRate,
          :final channels,
          :final timestamp,
          :final pcm
        ) =>
          SessionAudioPcm(
            sampleRate: sampleRate,
            channels: channels,
            timestamp: timestamp,
            pcm: pcm,
          ),
        frb_core.SessionEvent_AudioVolume(:final left, :final right) =>
          SessionAudioVolume(left: left, right: right),
        frb_core.SessionEvent_AudioPitch(:final pitch) =>
          SessionAudioPitch(pitch: pitch),
        frb_core.SessionEvent_AudioClose() => const SessionAudioClose(),
        frb_core.SessionEvent_Frame(:final width, :final height, :final rgba) =>
          SessionFrame(width: width, height: height, rgba: rgba),
        frb_core.SessionEvent_FramePatch(
          :final x,
          :final y,
          :final width,
          :final height,
          :final rgba
        ) =>
          SessionFramePatch(
            x: x,
            y: y,
            width: width,
            height: height,
            rgba: rgba,
          ),
        frb_core.SessionEvent_PointerDefault() => const SessionPointerDefault(),
        frb_core.SessionEvent_PointerHidden() => const SessionPointerHidden(),
        frb_core.SessionEvent_PointerPosition(:final x, :final y) =>
          SessionPointerPosition(x: x, y: y),
        frb_core.SessionEvent_PointerBitmap(
          :final width,
          :final height,
          :final hotspotX,
          :final hotspotY,
          :final rgba
        ) =>
          SessionPointerBitmap(
            width: width,
            height: height,
            hotspotX: hotspotX,
            hotspotY: hotspotY,
            rgba: rgba,
          ),
      };

  @override
  Future<P2pTunnelHandle> startP2pHost(P2pHostConfig config) async {
    final tunnel = await frb_p2p.startP2PHost(
      config: frb_p2p.FfiP2pHostConfig(
        server: config.server,
        room: config.room,
        token: config.token,
        target: config.target,
        punchWindowMs: BigInt.from(config.punchWindowMs),
        forceRelay: config.forceRelay,
      ),
    );
    return _FrbP2pTunnelHandle(tunnel);
  }

  @override
  Future<P2pTunnelHandle> startP2pGuest(P2pGuestConfig config) async {
    final tunnel = await frb_p2p.startP2PGuest(
      config: frb_p2p.FfiP2pGuestConfig(
        server: config.server,
        room: config.room,
        token: config.token,
        listen: config.listen,
        punchWindowMs: BigInt.from(config.punchWindowMs),
        forceRelay: config.forceRelay,
      ),
    );
    return _FrbP2pTunnelHandle(tunnel);
  }

  @override
  Future<SessionSnapshot> attachExternalTexture(
      int sessionId, int textureId) async {
    final handle = _textureHandle(textureId);
    await _sessions.attachTexture(
      sessionId: BigInt.from(sessionId),
      texture: handle,
    );
    final snap = await _sessions.snapshot(sessionId: BigInt.from(sessionId));
    return _mapSnapshot(snap);
  }

  @override
  Future<void> detachExternalTexture(int sessionId) =>
      _sessions.detachTexture(sessionId: BigInt.from(sessionId));

  @override
  Future<SessionSnapshot> updateDisplay(
    int sessionId,
    int width,
    int height,
    int refreshHz,
  ) async {
    final snap = await _sessions.updateDisplay(
      sessionId: BigInt.from(sessionId),
      width: width,
      height: height,
      refreshHz: refreshHz,
    );
    return _mapSnapshot(snap);
  }

  @override
  Future<List<SessionSnapshot>> listSnapshots() async {
    final list = await _sessions.listSnapshots();
    return list.map(_mapSnapshot).toList();
  }

  @override
  Future<void> sendPointerMove(int sessionId, int x, int y) async {
    await _sessions.sendInput(
      sessionId: BigInt.from(sessionId),
      event: frb_core.InputEvent.pointerMove(x: x, y: y),
    );
  }

  @override
  Future<void> sendPointerButton(
    int sessionId,
    int button,
    bool pressed,
    int x,
    int y,
  ) async {
    await _sessions.sendInput(
      sessionId: BigInt.from(sessionId),
      event: frb_core.InputEvent.pointerButton(
        button: button,
        pressed: pressed,
        x: x,
        y: y,
      ),
    );
  }

  @override
  Future<void> sendScroll(int sessionId, int dx, int dy) async {
    await _sessions.sendInput(
      sessionId: BigInt.from(sessionId),
      event: frb_core.InputEvent.scroll(dx: dx, dy: dy),
    );
  }

  @override
  Future<void> sendKey(
      int sessionId, int keysym, int keycode, bool pressed) async {
    await _sessions.sendInput(
      sessionId: BigInt.from(sessionId),
      event: frb_core.InputEvent.key(
        keysym: keysym,
        keycode: keycode,
        pressed: pressed,
      ),
    );
  }

  @override
  Future<void> sendClipboardText(int sessionId, String text) async {
    await _sessions.sendClipboardText(
      sessionId: BigInt.from(sessionId),
      text: text,
    );
  }

  @override
  Future<void> closeSession(int sessionId) async {
    await _sessions.closeSession(sessionId: BigInt.from(sessionId));
  }

  frb.ExternalTextureHandle _textureHandle(int textureId) {
    if (Platform.isWindows) {
      return frb.ExternalTextureHandle.d3D11SharedHandle(
          handle: BigInt.from(textureId));
    }
    if (Platform.isAndroid) {
      return frb.ExternalTextureHandle.androidSurfaceTexture(
          textureId: textureId);
    }
    throw UnsupportedError(
      'Unsupported platform for external texture: ${Platform.operatingSystem}',
    );
  }

  SessionSnapshot _mapSnapshot(frb.SessionSnapshot snap) => SessionSnapshot(
        sessionId: snap.sessionId.toInt(),
        host: snap.host,
        protocol: _fromGenProtocol(snap.protocol),
        h264Only: snap.negotiatedCodec == frb_core.VideoCodec.h264,
        width: snap.width,
        height: snap.height,
        connected: snap.connected,
        textureId: _textureId(snap.texture),
      );

  int? _textureId(frb.ExternalTextureHandle texture) => switch (texture) {
        frb.ExternalTextureHandle_D3d11SharedHandle(:final handle) =>
          handle.toInt(),
        frb.ExternalTextureHandle_AndroidSurfaceTexture(:final textureId) =>
          _platformIntToInt(textureId),
        frb.ExternalTextureHandle_Unassigned() => null,
      };
}

int _platformIntToInt(dynamic value) =>
    value is BigInt ? value.toInt() : value as int;

frb_core.ProtocolKind _toGenProtocol(ProtocolKind kind) => switch (kind) {
      ProtocolKind.appleScreenSharing =>
        frb_core.ProtocolKind.appleScreenSharing,
      ProtocolKind.rdp => frb_core.ProtocolKind.rdp,
      ProtocolKind.vnc => frb_core.ProtocolKind.vnc,
      ProtocolKind.ssh => frb_core.ProtocolKind.ssh,
    };

ProtocolKind _fromGenProtocol(frb_core.ProtocolKind kind) => switch (kind) {
      frb_core.ProtocolKind.appleScreenSharing =>
        ProtocolKind.appleScreenSharing,
      frb_core.ProtocolKind.rdp => ProtocolKind.rdp,
      frb_core.ProtocolKind.vnc => ProtocolKind.vnc,
      frb_core.ProtocolKind.ssh => ProtocolKind.ssh,
    };

class _FrbAudioPlayerHandle implements AudioPlayerHandle {
  _FrbAudioPlayerHandle(this._player);

  final frb.FfiAudioPlayer _player;

  @override
  Future<void> writePcm({
    required int sampleRate,
    required int channels,
    required int timestamp,
    required List<int> pcm,
  }) =>
      _player.writePcm(
        sampleRate: sampleRate,
        channels: channels,
        timestamp: timestamp,
        pcm: pcm,
      );

  @override
  Future<void> setVolume(AudioVolumeLevel volume) {
    volume.validate();
    return _player.setVolume(left: volume.left, right: volume.right);
  }

  @override
  Future<AudioVolumeLevel> volume() async {
    final current = await _player.volume();
    return AudioVolumeLevel(left: current.left, right: current.right);
  }

  @override
  Future<void> setPitch(int pitch) {
    if (pitch < 0 || pitch > 0xFFFFFFFF) {
      throw RangeError.range(pitch, 0, 0xFFFFFFFF, 'pitch');
    }
    return _player.setPitch(pitch: pitch);
  }

  @override
  Future<int> pitch() => _player.pitch();

  @override
  Future<void> flush() => _player.flush();

  @override
  Future<bool> close() => _player.close();
}

class _FrbP2pTunnelHandle implements P2pTunnelHandle {
  _FrbP2pTunnelHandle(this._tunnel);

  final frb_p2p.FfiP2PTunnel _tunnel;

  @override
  Future<P2pTunnelState> currentState() async {
    final state = await _tunnel.state();
    return P2pTunnelState(
      active: state.active,
      path: switch (state.path) {
        frb_p2p.FfiTunnelPath.direct => TunnelPath.direct,
        frb_p2p.FfiTunnelPath.relay => TunnelPath.relay,
      },
      room: state.room,
      peerAddr: state.peerAddr,
      localListenAddr: state.localListenAddr,
      targetAddr: state.targetAddr,
    );
  }

  @override
  Future<bool> stop() => _tunnel.stop();
}
