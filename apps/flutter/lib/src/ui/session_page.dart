import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../bridge/pr_ffi_api.dart';
import '../models/device.dart';
import 'app_theme.dart';
import 'host_trust_dialog.dart';
import 'keysym.dart';

/// 远端画面在手机屏幕上的适配方式。
enum _DisplayFit { contain, fill, cover }

extension _DisplayFitX on _DisplayFit {
  String get label => switch (this) {
        _DisplayFit.contain => '适应',
        _DisplayFit.fill => '铺满',
        _DisplayFit.cover => '裁切',
      };

  IconData get icon => switch (this) {
        _DisplayFit.contain => Icons.fit_screen_outlined,
        _DisplayFit.fill => Icons.open_in_full_rounded,
        _DisplayFit.cover => Icons.zoom_out_map_rounded,
      };

  _DisplayFit get next => switch (this) {
        _DisplayFit.contain => _DisplayFit.fill,
        _DisplayFit.fill => _DisplayFit.cover,
        _DisplayFit.cover => _DisplayFit.contain,
      };
}

/// 远端画面在视口中的绘制矩形与坐标换算。
class _ViewportGeometry {
  const _ViewportGeometry({
    required this.rect,
    required this.scaleX,
    required this.scaleY,
  });

  final Rect rect;

  /// 每个远端桌面像素对应的视口逻辑像素。
  final double scaleX;
  final double scaleY;

  Offset toDesktop(Offset local, double desktopWidth, double desktopHeight) {
    if (desktopWidth <= 0 ||
        desktopHeight <= 0 ||
        rect.width <= 0 ||
        rect.height <= 0) {
      return Offset.zero;
    }
    final x = ((local.dx - rect.left) / rect.width * desktopWidth)
        .clamp(0.0, desktopWidth - 1.0)
        .toDouble();
    final y = ((local.dy - rect.top) / rect.height * desktopHeight)
        .clamp(0.0, desktopHeight - 1.0)
        .toDouble();
    return Offset(x, y);
  }

  Offset fromDesktop(
      Offset desktop, double desktopWidth, double desktopHeight) {
    if (desktopWidth <= 0 || desktopHeight <= 0) return Offset.zero;
    return Offset(
      rect.left + desktop.dx / desktopWidth * rect.width,
      rect.top + desktop.dy / desktopHeight * rect.height,
    );
  }
}

/// 远端光标叠加层渲染快照，通过 [ValueNotifier] 只重建光标子树，
/// 避免每次指针移动都触发整页重建。
class _CursorSnapshot {
  const _CursorSnapshot({
    required this.position,
    required this.visible,
    this.bitmap,
    this.bitmapWidth = 0,
    this.bitmapHeight = 0,
    this.hotspotX = 0,
    this.hotspotY = 0,
  });

  final Offset position;
  final bool visible;
  final ui.Image? bitmap;
  final int bitmapWidth;
  final int bitmapHeight;
  final int hotspotX;
  final int hotspotY;
}

const MethodChannel _screenChannel = MethodChannel('p2p_remote/screen');

const _resolutionPresets = <({String label, int width, int height})>[
  (label: '1280×720 单屏', width: 1280, height: 720),
  (label: '1920×1080 单屏', width: 1920, height: 1080),
  (label: '2560×1440 单屏', width: 2560, height: 1440),
  (label: '4480×1440 双屏', width: 4480, height: 1440),
  (label: '3840×1080 双屏', width: 3840, height: 1080),
  (label: '1920×2160 双屏', width: 1920, height: 2160),
];

const _shortcuts = <({String label, List<int> keys})>[
  (label: 'Esc', keys: [0xFF1B]),
  (label: 'Tab', keys: [0xFF09]),
  (label: 'Enter', keys: [0xFF0D]),
  (label: 'Backspace', keys: [0xFF08]),
  (label: 'Delete', keys: [0xFFFF]),
  (label: 'Win', keys: [0xFFEB]),
  (label: 'Ctrl+C', keys: [0xFFE3, 0x63]),
  (label: 'Ctrl+V', keys: [0xFFE3, 0x76]),
  (label: 'Ctrl+X', keys: [0xFFE3, 0x78]),
  (label: 'Ctrl+Z', keys: [0xFFE3, 0x7A]),
  (label: 'Ctrl+A', keys: [0xFFE3, 0x61]),
  (label: 'Ctrl+S', keys: [0xFFE3, 0x73]),
  (label: 'Ctrl+Alt+Del', keys: [0xFFE3, 0xFFE9, 0xFFFF]),
  (label: 'Alt+Tab', keys: [0xFFE9, 0xFF09]),
  (label: 'Alt+F4', keys: [0xFFE9, 0xFFC1]),
  (label: 'F5', keys: [0xFFC2]),
  (label: 'F11', keys: [0xFFC8]),
  (label: 'PgUp', keys: [0xFF55]),
  (label: 'PgDn', keys: [0xFF56]),
  (label: 'Home', keys: [0xFF50]),
  (label: 'End', keys: [0xFF57]),
];

/// 远程会话页：
/// - 连接前收集内存态凭据（密码与可选 TLS 证书指纹，不落盘）并启动真实协议传输
/// - 轮询内核会话事件与快照（连接/认证/断开原因、远端桌面尺寸变化、主机证书 TOFU）
/// - 音频事件（PCM/音量/关闭）经 `AudioPlayerHandle` 播放，页面销毁时释放播放器
/// - 远端帧 RGBA8 合并解码并用 `RawImage` 显示，支持适应/铺满/裁切自适应与横竖屏旋转
/// - 独立叠加远端光标（默认箭头 / 服务端位图 / 隐藏），避免光标闪烁或消失
/// - 直触 / 触控板双模式；单指拖动、双指滚动、长按右键、滚轮与硬件键盘转发
/// - 剪贴板同步、软键盘文本发送、粘性修饰键、常用快捷键与动态分辨率/双屏布局
class SessionPage extends StatefulWidget {
  const SessionPage({
    super.key,
    required this.device,
    required this.bridge,
    this.onDeviceUpdated,
  });

  final RemoteDevice device;
  final PrFfiBridge bridge;
  final ValueChanged<RemoteDevice>? onDeviceUpdated;

  @override
  State<SessionPage> createState() => _SessionPageState();
}

class _ConnectCredentials {
  const _ConnectCredentials({
    required this.username,
    required this.password,
    required this.pin,
  });

  final String username;
  final String password;
  final String pin;
}

class _SessionPageState extends State<SessionPage> {
  int? _sessionId;
  SessionSnapshot? _snapshot;
  Timer? _pollTimer;
  bool _refreshing = false;
  String _status = '正在初始化会话...';
  String? _disconnectReason;
  String? _password;
  String? _username;
  List<String> _trustedPins = const [];
  AudioPlayerHandle? _audioPlayer;
  SessionHostCertificate? _pendingCertificate;
  bool _handlingCertificate = false;

  ui.Image? _frameImage;
  Uint8List? _frameBuffer;
  int _frameBufferWidth = 0;
  int _frameBufferHeight = 0;
  bool _frameDirty = false;
  int _frameGeneration = 0;
  bool _decodingFrame = false;
  bool _hasFrameImage = false;
  DateTime? _decodeStartedAt;
  (int, int)? _lastDecodeTarget;

  /// 单帧解码目标像素上限，避免高分辨率横屏/桌面场景每帧按原始分辨率解码。
  static const int _maxDecodePixels = 1920 * 1080;

  /// 帧解码期间暂缓事件轮询形成背压；超过该时长后恢复轮询，避免异常时状态刷新被卡住。
  static const Duration _decodePollPauseLimit = Duration(milliseconds: 250);
  final ValueNotifier<ui.Image?> _frameImageNotifier =
      ValueNotifier<ui.Image?>(null);

  /// 最近一次布局得到的视口逻辑尺寸与像素密度，用于按显示尺寸缩小帧解码目标。
  Size? _viewportSize;
  double _devicePixelRatio = 1.0;

  /// 音频写入与事件轮询解耦：AudioTrack 阻塞写不会拖住画面帧刷新。
  final List<SessionEvent> _audioQueue = [];
  bool _audioPumpRunning = false;

  int _pollTicks = 0;
  bool _viewportDecodePending = false;

  bool _trackpadMode = false;
  bool _holdingPointer = false;
  Offset _cursor = const Offset(960, 540);
  final ValueNotifier<_CursorSnapshot> _cursorNotifier =
      ValueNotifier<_CursorSnapshot>(
    const _CursorSnapshot(position: Offset(960, 540), visible: true),
  );

  bool _cursorVisible = true;
  ui.Image? _cursorBitmap;
  int _cursorBitmapWidth = 0;
  int _cursorBitmapHeight = 0;
  int _cursorHotspotX = 0;
  int _cursorHotspotY = 0;
  int _cursorBitmapSignature = 0;
  int _cursorRequestId = 0;

  _DisplayFit _fitMode = _DisplayFit.contain;
  bool _forceLandscape = false;
  bool _dockExpanded = true;
  bool _fullscreen = false;
  bool _controlsVisible = true;
  bool _dockExpandedBeforeFullscreen = true;
  Timer? _controlsHideTimer;

  final Map<int, Offset> _touchPointers = {};
  Offset? _twoFingerCenter;
  double _scrollAccumX = 0;
  double _scrollAccumY = 0;
  bool _multiTouchScrollUsed = false;

  final Set<int> _heldModifiers = {};
  final FocusNode _keyboardFocus =
      FocusNode(debugLabel: 'remote-session-keyboard');
  final Map<PhysicalKeyboardKey, int> _pressedPhysicalKeys = {};

  bool get _needsCredentials =>
      widget.device.protocol == ProtocolKind.rdp ||
      widget.device.protocol == ProtocolKind.vnc;

  @override
  void initState() {
    super.initState();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
    unawaited(_setKeepScreenOn(true));
    WidgetsBinding.instance.addPostFrameCallback((_) => _initSession());
  }

  Future<void> _setKeepScreenOn(bool enabled) async {
    try {
      await _screenChannel.invokeMethod<void>('keepScreenOn', enabled);
    } catch (_) {
      // 非 Android 平台没有该原生通道，忽略即可。
    }
  }

  Future<void> _initSession() async {
    final credentials = _needsCredentials
        ? await showDialog<_ConnectCredentials>(
            context: context,
            barrierDismissible: false,
            builder: (_) => _ConnectDialog(device: widget.device),
          )
        : const _ConnectCredentials(username: '', password: '', pin: '');
    if (!mounted) return;
    if (credentials == null) {
      if (Navigator.of(context).canPop()) Navigator.of(context).pop();
      return;
    }
    _password = credentials.password.isEmpty ? null : credentials.password;
    final username = credentials.username.trim();
    _username = username.isEmpty ? null : username;
    if (_sessionDevice.username != widget.device.username) {
      widget.onDeviceUpdated?.call(_sessionDevice);
    }
    final pin = credentials.pin.trim();
    _trustedPins = pin.isEmpty ? const [] : [pin];
    await _startSession();
  }

  RemoteDevice get _sessionDevice {
    final username = _username;
    if (username == null || username == widget.device.username) {
      return widget.device;
    }
    return RemoteDevice(
      id: widget.device.id,
      name: widget.device.name,
      host: widget.device.host,
      port: widget.device.port,
      protocol: widget.device.protocol,
      username: username,
      group: widget.device.group,
      h264Only: widget.device.h264Only,
    );
  }

  Future<void> _startSession() async {
    try {
      final id = await widget.bridge.createSession(
        _sessionDevice,
        password: _password,
        tlsCertSha256Pins: _trustedPins,
      );
      if (!mounted) return;
      if (_audioPlayer == null && _needsCredentials) {
        try {
          _audioPlayer = await widget.bridge.openAudioPlayer();
        } catch (_) {
          _audioPlayer = null;
        }
      }
      if (!mounted) return;
      final list = await widget.bridge.listSnapshots();
      if (!mounted) return;
      final previousImage = _frameImage;
      _frameImage = null;
      _frameImageNotifier.value = null;
      _hasFrameImage = false;
      _lastDecodeTarget = null;
      _frameBuffer = null;
      _frameBufferWidth = 0;
      _frameBufferHeight = 0;
      _frameDirty = false;
      _decodeStartedAt = null;
      _frameGeneration += 1;
      _disposeImageAfterFrame(previousImage);
      final previousCursor = _cursorBitmap;
      _resetCursorState();
      _disposeImageAfterFrame(previousCursor);
      _audioQueue.clear();
      _pollTicks = 0;
      _pressedPhysicalKeys.clear();
      _heldModifiers.clear();
      _holdingPointer = false;
      _touchPointers.clear();
      _twoFingerCenter = null;
      _multiTouchScrollUsed = false;
      _scrollAccumX = 0;
      _scrollAccumY = 0;
      setState(() {
        _sessionId = id;
        _snapshot = list.where((s) => s.sessionId == id).firstOrNull;
        _status = '正在连接...';
        _disconnectReason = null;
      });
      _pollTimer?.cancel();
      _pollTimer = Timer.periodic(
        const Duration(milliseconds: 16),
        (_) => _refreshSession(),
      );
      await _refreshSession();
    } catch (err) {
      if (!mounted) return;
      setState(() {
        _status = '会话创建失败';
        _disconnectReason = '$err';
      });
    }
  }

  void _resetCursorState() {
    _cursorRequestId += 1;
    _cursorBitmap = null;
    _cursorBitmapWidth = 0;
    _cursorBitmapHeight = 0;
    _cursorHotspotX = 0;
    _cursorHotspotY = 0;
    _cursorBitmapSignature = 0;
    _cursorVisible = true;
    _syncCursorNotifier();
  }

  void _syncCursorNotifier() {
    _cursorNotifier.value = _CursorSnapshot(
      position: _cursor,
      visible: _cursorVisible,
      bitmap: _cursorBitmap,
      bitmapWidth: _cursorBitmapWidth,
      bitmapHeight: _cursorBitmapHeight,
      hotspotX: _cursorHotspotX,
      hotspotY: _cursorHotspotY,
    );
  }

  void _setPointerDefault() {
    _cursorRequestId += 1;
    final previous = _cursorBitmap;
    if (_cursorVisible && previous == null) return;
    _cursorBitmap = null;
    _cursorBitmapSignature = 0;
    _cursorVisible = true;
    _syncCursorNotifier();
    _disposeImageAfterFrame(previous);
  }

  void _setPointerHidden() {
    _cursorRequestId += 1;
    if (!_cursorVisible) return;
    _cursorVisible = false;
    _syncCursorNotifier();
  }

  int _cursorSignature(
    int width,
    int height,
    int hotspotX,
    int hotspotY,
    Uint8List rgba,
  ) {
    var hash = 0xcbf29ce484222325;
    void mix(int value) {
      hash ^= value & 0xFFFFFFFF;
      hash = (hash * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF;
    }

    mix(width);
    mix(height);
    mix(hotspotX);
    mix(hotspotY);
    for (final byte in rgba) {
      mix(byte);
    }
    return hash;
  }

  Future<void> _applyPointerBitmap(
    int width,
    int height,
    int hotspotX,
    int hotspotY,
    Uint8List rgba,
  ) async {
    if (width <= 0 || height <= 0 || rgba.length != width * height * 4) return;
    final signature = _cursorSignature(width, height, hotspotX, hotspotY, rgba);
    if (signature == _cursorBitmapSignature && _cursorBitmap != null) {
      if (!_cursorVisible && mounted) {
        _cursorVisible = true;
        _syncCursorNotifier();
      }
      return;
    }
    final requestId = ++_cursorRequestId;
    final completer = Completer<ui.Image>();
    ui.decodeImageFromPixels(
      Uint8List.fromList(rgba),
      width,
      height,
      ui.PixelFormat.rgba8888,
      completer.complete,
    );
    final ui.Image image;
    try {
      image = await completer.future;
    } catch (_) {
      return;
    }
    if (!mounted || requestId != _cursorRequestId) {
      image.dispose();
      return;
    }
    final previous = _cursorBitmap;
    _cursorBitmap = image;
    _cursorBitmapWidth = width;
    _cursorBitmapHeight = height;
    _cursorHotspotX = hotspotX;
    _cursorHotspotY = hotspotY;
    _cursorBitmapSignature = signature;
    _cursorVisible = true;
    _syncCursorNotifier();
    _disposeImageAfterFrame(previous);
  }

  Future<void> _refreshSession() async {
    final id = _sessionId;
    if (id == null || _refreshing) return;
    // 帧解码尚未完成时暂缓拉取事件：Rust 端只保留一个未消费帧补丁并在后续拍补发最新
    // 差分，跨 FFI 与缓冲拷贝节奏随实际显示速度自然收敛，避免事件/整帧在队列堆积。
    final decodeStartedAt = _decodeStartedAt;
    if (_decodingFrame &&
        decodeStartedAt != null &&
        DateTime.now().difference(decodeStartedAt) < _decodePollPauseLimit) {
      return;
    }
    _refreshing = true;
    try {
      List<SessionEvent> events;
      List<SessionSnapshot> snapshots;
      try {
        events = await widget.bridge.drainSessionEvents(id);
        // 会话快照仅在未知或周期性对账时拉取，减少每帧一次额外 FFI 往返。
        if (_snapshot == null || _pollTicks % 30 == 0) {
          snapshots = await widget.bridge.listSnapshots();
        } else {
          snapshots = const [];
        }
        _pollTicks += 1;
      } catch (_) {
        _stopPolling();
        return;
      }
      if (!mounted) return;

      var status = _status;
      var disconnectReason = _disconnectReason;
      var snapshot = _snapshot;
      var cursor = _cursor;
      var stopPolling = false;
      String? clipboard;
      SessionHostCertificate? hostCertificate;
      var frameDirty = false;
      final audioEvents = <SessionEvent>[];
      for (final event in events) {
        switch (event) {
          case SessionConnecting():
            status = '正在连接...';
          case SessionAuthenticating():
            status = '正在认证...';
          case SessionConnected(:final width, :final height):
            status = '已连接';
            snapshot = (snapshot ??
                    SessionSnapshot(
                      sessionId: id,
                      host: widget.device.host,
                      protocol: widget.device.protocol,
                      h264Only: widget.device.h264Only,
                      width: width,
                      height: height,
                      connected: true,
                    ))
                .copyWith(width: width, height: height, connected: true);
            cursor = Offset(width / 2, height / 2);
          case SessionDisconnected(:final reason):
            status = '连接已断开';
            disconnectReason = reason;
            snapshot = snapshot?.copyWith(connected: false);
            stopPolling = true;
          case SessionClipboardText(:final text):
            clipboard = text;
          case SessionHostCertificate(
              :final certificateDer,
              :final fingerprintSha256
            ):
            hostCertificate = SessionHostCertificate(
              certificateDer: certificateDer,
              fingerprintSha256: fingerprintSha256,
            );
          case SessionAudioPcm():
            audioEvents.add(event);
          case SessionAudioVolume():
            audioEvents.add(event);
          case SessionAudioPitch():
            audioEvents.add(event);
          case SessionAudioClose():
            audioEvents.add(event);
          case SessionFrame(:final width, :final height, :final rgba):
            if (width <= 0 ||
                height <= 0 ||
                rgba.length != width * height * 4) {
              break;
            }
            _frameBuffer = rgba;
            _frameBufferWidth = width;
            _frameBufferHeight = height;
            frameDirty = true;
          case SessionFramePatch():
            final buffer = _frameBuffer;
            if (buffer != null &&
                applyFramePatch(
                  buffer,
                  _frameBufferWidth,
                  _frameBufferHeight,
                  event,
                )) {
              frameDirty = true;
            }
          case SessionPointerDefault():
            _setPointerDefault();
          case SessionPointerHidden():
            _setPointerHidden();
          case SessionPointerPosition(:final x, :final y):
            cursor = Offset(x.toDouble(), y.toDouble());
          case SessionPointerBitmap(
              :final width,
              :final height,
              :final hotspotX,
              :final hotspotY,
              :final rgba
            ):
            unawaited(_applyPointerBitmap(
              width,
              height,
              hotspotX,
              hotspotY,
              rgba,
            ));
        }
      }
      if (hostCertificate != null) {
        _pendingCertificate = hostCertificate;
        status = '正在确认主机证书...';
        disconnectReason = null;
        stopPolling = true;
      }
      final latest = snapshots.where((s) => s.sessionId == id).firstOrNull;
      if (latest != null) {
        final current = snapshot;
        if (current == null ||
            latest.width != current.width ||
            latest.height != current.height ||
            latest.connected != current.connected ||
            latest.textureId != current.textureId) {
          snapshot = latest;
        }
      }
      final current = _snapshot;
      if (cursor != _cursor) {
        _cursor = cursor;
        _syncCursorNotifier();
      }
      final changed = status != _status ||
          disconnectReason != _disconnectReason ||
          snapshot != null &&
              (current == null ||
                  snapshot.width != current.width ||
                  snapshot.height != current.height ||
                  snapshot.connected != current.connected ||
                  snapshot.textureId != current.textureId);
      if (changed) {
        setState(() {
          _status = status;
          _disconnectReason = disconnectReason;
          _snapshot = snapshot ?? current;
        });
        if (disconnectReason != null && _fullscreen) {
          _exitFullscreen();
        }
      }
      if (stopPolling) _stopPolling();
      if (clipboard != null) {
        unawaited(_handleRemoteClipboard(clipboard));
      }
      if (frameDirty) {
        _scheduleFrameDecode();
      }
      if (audioEvents.isNotEmpty) {
        _enqueueAudioEvents(audioEvents);
      }
      if (_pendingCertificate != null && !_handlingCertificate) {
        unawaited(_handlePendingCertificate());
      }
    } finally {
      _refreshing = false;
    }
  }

  void _scheduleFrameDecode() {
    _frameDirty = true;
    if (_decodingFrame) return;
    _decodingFrame = true;
    unawaited(_drainPendingFrames());
  }

  /// 视口或适配模式变化后，若解码目标尺寸改变则按新尺寸重新解码当前帧缓冲。
  void _scheduleViewportReDecode() {
    if (_viewportDecodePending) return;
    _viewportDecodePending = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _viewportDecodePending = false;
      if (!mounted) return;
      final w = _frameBufferWidth;
      final h = _frameBufferHeight;
      if (_frameBuffer == null || w <= 0 || h <= 0) return;
      final target = _decodeTargetSize(w, h) ?? (w, h);
      if (target != _lastDecodeTarget) {
        _scheduleFrameDecode();
      }
    });
  }

  Future<void> _drainPendingFrames() async {
    try {
      while (mounted) {
        if (!_frameDirty) return;
        _frameDirty = false;
        final width = _frameBufferWidth;
        final height = _frameBufferHeight;
        final buffer = _frameBuffer;
        if (buffer == null ||
            width <= 0 ||
            height <= 0 ||
            buffer.length != width * height * 4) {
          continue;
        }
        final generation = _frameGeneration;
        final target = _decodeTargetSize(width, height);
        _decodeStartedAt = DateTime.now();
        final image = await _decodeFrame(
          width,
          height,
          buffer,
          targetWidth: target?.$1,
          targetHeight: target?.$2,
        );
        if (!mounted) {
          image.dispose();
          return;
        }
        if (generation != _frameGeneration) {
          image.dispose();
          continue;
        }
        _lastDecodeTarget = target ?? (width, height);
        final previous = _frameImage;
        _frameImage = image;
        _frameImageNotifier.value = image;
        if (!_hasFrameImage) {
          _hasFrameImage = true;
          setState(() {});
        }
        _disposeImageAfterFrame(previous);
      }
    } finally {
      _decodeStartedAt = null;
      _decodingFrame = false;
    }
  }

  /// 按当前视口与适配模式计算解码目标尺寸（设备像素），源帧更小时返回 null。
  (int, int)? _decodeTargetSize(int width, int height) {
    final viewport = _viewportSize;
    if (viewport == null ||
        viewport.width <= 0 ||
        viewport.height <= 0 ||
        _devicePixelRatio <= 0) {
      return null;
    }
    final vw = viewport.width * _devicePixelRatio;
    final vh = viewport.height * _devicePixelRatio;
    double scaleX;
    double scaleY;
    switch (_fitMode) {
      case _DisplayFit.contain:
        final scale = (vw / width < vh / height ? vw / width : vh / height)
            .clamp(0.0, 1.0);
        scaleX = scale;
        scaleY = scale;
      case _DisplayFit.fill:
        scaleX = (vw / width).clamp(0.0, 1.0);
        scaleY = (vh / height).clamp(0.0, 1.0);
      case _DisplayFit.cover:
        final scale = (vw / width > vh / height ? vw / width : vh / height)
            .clamp(0.0, 1.0);
        scaleX = scale;
        scaleY = scale;
    }
    var tw = (width * scaleX).round().clamp(1, width);
    var th = (height * scaleY).round().clamp(1, height);
    if (tw * th > _maxDecodePixels) {
      final factor = math.sqrt(_maxDecodePixels / (tw * th));
      tw = (tw * factor).round().clamp(1, tw);
      th = (th * factor).round().clamp(1, th);
    }
    if (tw >= width && th >= height) return null;
    return (tw, th);
  }

  void _disposeImageAfterFrame(ui.Image? image) {
    if (image == null) return;
    final binding = WidgetsBinding.instance;
    binding.addPostFrameCallback((_) => image.dispose());
    binding.scheduleFrame();
  }

  Future<ui.Image> _decodeFrame(
    int width,
    int height,
    Uint8List buffer, {
    int? targetWidth,
    int? targetHeight,
  }) {
    final completer = Completer<ui.Image>();
    // `decodeImageFromPixels` 会在返回前同步把像素复制到 ImmutableBuffer，
    // 因此可直接传入可变的 `_frameBuffer`，省去每帧一次整幅拷贝。
    ui.decodeImageFromPixels(
      buffer,
      width,
      height,
      ui.PixelFormat.rgba8888,
      completer.complete,
      targetWidth: targetWidth,
      targetHeight: targetHeight,
      allowUpscaling: false,
    );
    return completer.future;
  }

  void _enqueueAudioEvents(List<SessionEvent> events) {
    _audioQueue.addAll(events);
    // 极端积压时丢弃最旧的音频包，保证实时性与内存上限。
    if (_audioQueue.length > 256) {
      _audioQueue.removeRange(0, _audioQueue.length - 256);
    }
    if (_audioPumpRunning) return;
    _audioPumpRunning = true;
    unawaited(_drainAudioQueue());
  }

  Future<void> _drainAudioQueue() async {
    try {
      while (mounted && _audioQueue.isNotEmpty) {
        final batch = List<SessionEvent>.of(_audioQueue);
        _audioQueue.clear();
        await _applyAudioEvents(batch);
      }
    } finally {
      _audioPumpRunning = false;
    }
  }

  Future<void> _applyAudioEvents(List<SessionEvent> events) async {
    final player = _audioPlayer;
    if (player == null) return;
    for (final event in events) {
      try {
        switch (event) {
          case SessionAudioPcm(
              :final sampleRate,
              :final channels,
              :final timestamp,
              :final pcm
            ):
            await player.writePcm(
              sampleRate: sampleRate,
              channels: channels,
              timestamp: timestamp,
              pcm: pcm,
            );
          case SessionAudioVolume(:final left, :final right):
            await player.setVolume(AudioVolumeLevel(left: left, right: right));
          case SessionAudioPitch(:final pitch):
            await player.setPitch(pitch);
          case SessionAudioClose():
            await player.flush();
          default:
            break;
        }
      } catch (_) {
        // 平台音频设备异常不应中断会话事件轮询。
      }
    }
  }

  Future<void> _handlePendingCertificate() async {
    final pending = _pendingCertificate;
    if (pending == null || _handlingCertificate) return;
    _pendingCertificate = null;
    _handlingCertificate = true;
    try {
      final oldId = _sessionId;
      _sessionId = null;
      if (oldId != null) {
        try {
          await widget.bridge.closeSession(oldId);
        } catch (_) {
          // 旧会话可能已因证书校验失败被内核标记断开。
        }
      }
      if (!mounted) return;
      final accepted = await verifyAndConfirmHostTrust(
        context,
        bridge: widget.bridge,
        host: widget.device.host,
        port: widget.device.port,
        publicKeyDer: pending.certificateDer,
      );
      if (!mounted) return;
      if (!accepted) {
        setState(() {
          _status = '连接已断开';
          _disconnectReason = '未信任主机证书（${pending.fingerprintSha256}）';
          _snapshot = _snapshot?.copyWith(connected: false);
        });
        return;
      }
      final check = await widget.bridge.verifyHostKey(
        host: widget.device.host,
        port: widget.device.port,
        publicKeyDer: pending.certificateDer,
      );
      if (!mounted) return;
      if (!check.trusted) {
        setState(() {
          _status = '连接已断开';
          _disconnectReason = '主机证书尚未被信任';
          _snapshot = _snapshot?.copyWith(connected: false);
        });
        return;
      }
      _trustedPins = [check.fingerprintSha256];
      await _startSession();
    } catch (err) {
      if (!mounted) return;
      setState(() {
        _status = '连接已断开';
        _disconnectReason = '主机证书确认失败：$err';
        _snapshot = _snapshot?.copyWith(connected: false);
      });
    } finally {
      _handlingCertificate = false;
    }
  }

  void _stopPolling() {
    _pollTimer?.cancel();
    _pollTimer = null;
  }

  Future<void> _setResolution(int width, int height) async {
    final id = _sessionId;
    if (id == null) return;
    try {
      final updated = await widget.bridge.updateDisplay(id, width, height, 60);
      if (!mounted) return;
      setState(() {
        _snapshot = updated;
        _cursor = Offset(width / 2, height / 2);
      });
      _syncCursorNotifier();
      _showSnack('已请求切换显示布局：$width × $height');
    } catch (err) {
      if (!mounted) return;
      _showSnack('切换显示布局失败：$err', duration: const Duration(seconds: 3));
    }
  }

  Future<void> _reconnect() async {
    final oldId = _sessionId;
    _stopPolling();
    if (oldId != null) {
      try {
        await widget.bridge.closeSession(oldId);
      } catch (_) {
        // 旧会话可能已断开。
      }
    }
    if (!mounted) return;
    setState(() {
      _disconnectReason = null;
      _status = '正在重新连接...';
    });
    await _startSession();
  }

  Future<void> _toggleOrientation([bool? lock]) async {
    final next = lock ?? !_forceLandscape;
    if (next == _forceLandscape) return;
    setState(() => _forceLandscape = next);
    if (next) {
      await SystemChrome.setPreferredOrientations(const [
        DeviceOrientation.landscapeLeft,
        DeviceOrientation.landscapeRight,
      ]);
    } else {
      await SystemChrome.setPreferredOrientations(const []);
    }
    if (!mounted) return;
    _showSnack(next ? '已锁定横屏显示' : '已恢复自动旋转');
  }

  static const _controlsAutoHideDelay = Duration(seconds: 4);

  void _cancelControlsHideTimer() {
    _controlsHideTimer?.cancel();
    _controlsHideTimer = null;
  }

  void _scheduleControlsAutoHide() {
    _cancelControlsHideTimer();
    if (!_fullscreen) return;
    _controlsHideTimer = Timer(_controlsAutoHideDelay, () {
      if (!mounted || !_fullscreen || !_controlsVisible) return;
      setState(() => _controlsVisible = false);
    });
  }

  void _enterFullscreen() {
    _cancelControlsHideTimer();
    setState(() {
      _dockExpandedBeforeFullscreen = _dockExpanded;
      _dockExpanded = false;
      _fullscreen = true;
      _controlsVisible = false;
    });
    unawaited(
      SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky),
    );
    _showSnack('已进入全屏，点右侧边缘按钮可显示工具栏');
  }

  void _exitFullscreen() {
    _cancelControlsHideTimer();
    if (!_fullscreen) return;
    setState(() {
      _fullscreen = false;
      _controlsVisible = true;
      _dockExpanded = _dockExpandedBeforeFullscreen;
    });
  }

  void _toggleFullscreen() {
    if (_fullscreen) {
      _exitFullscreen();
    } else {
      _enterFullscreen();
    }
  }

  void _revealControls() {
    if (!_fullscreen) return;
    if (!_controlsVisible) {
      setState(() => _controlsVisible = true);
    }
    _scheduleControlsAutoHide();
  }

  void _handleControlsInteraction() {
    if (_fullscreen && _controlsVisible) {
      _scheduleControlsAutoHide();
    }
  }

  void _togglePointerMode() {
    setState(() => _trackpadMode = !_trackpadMode);
    _showSnack(
      _trackpadMode ? '触控板模式：单指拖动移动指针，双指滑动滚轮，点按点击' : '直触模式：点按/拖动直接作用于对应位置，长按右键',
    );
  }

  void _cycleFitMode() {
    setState(() => _fitMode = _fitMode.next);
    _scheduleViewportReDecode();
    final desc = switch (_fitMode) {
      _DisplayFit.contain => '完整显示桌面，保留黑边',
      _DisplayFit.fill => '拉伸桌面以铺满整个屏幕',
      _DisplayFit.cover => '等比放大并裁掉超出画面的部分',
    };
    _showSnack('屏幕适配：${_fitMode.label}（$desc）');
  }

  void _toggleModifier(int keysym) {
    final id = _sessionId;
    if (id == null) return;
    setState(() {
      if (_heldModifiers.remove(keysym)) {
        widget.bridge.sendKey(id, keysym, 0, false);
      } else {
        _heldModifiers.add(keysym);
        widget.bridge.sendKey(id, keysym, 0, true);
      }
    });
  }

  void _releaseAllModifiers() {
    final id = _sessionId;
    if (id == null) return;
    for (final k in _heldModifiers) {
      widget.bridge.sendKey(id, k, 0, false);
    }
    _heldModifiers.clear();
  }

  _ViewportGeometry _geometryFor(
    Size viewport,
    double desktopWidth,
    double desktopHeight,
  ) {
    if (desktopWidth <= 0 ||
        desktopHeight <= 0 ||
        viewport.width <= 0 ||
        viewport.height <= 0) {
      return _ViewportGeometry(
        rect: Offset.zero & viewport,
        scaleX: 1,
        scaleY: 1,
      );
    }
    switch (_fitMode) {
      case _DisplayFit.fill:
        return _ViewportGeometry(
          rect: Offset.zero & viewport,
          scaleX: viewport.width / desktopWidth,
          scaleY: viewport.height / desktopHeight,
        );
      case _DisplayFit.contain:
        final scale = math.min(
          viewport.width / desktopWidth,
          viewport.height / desktopHeight,
        );
        final width = desktopWidth * scale;
        final height = desktopHeight * scale;
        return _ViewportGeometry(
          rect: Rect.fromLTWH(
            (viewport.width - width) / 2,
            (viewport.height - height) / 2,
            width,
            height,
          ),
          scaleX: scale,
          scaleY: scale,
        );
      case _DisplayFit.cover:
        final scale = math.max(
          viewport.width / desktopWidth,
          viewport.height / desktopHeight,
        );
        final width = desktopWidth * scale;
        final height = desktopHeight * scale;
        return _ViewportGeometry(
          rect: Rect.fromLTWH(
            (viewport.width - width) / 2,
            (viewport.height - height) / 2,
            width,
            height,
          ),
          scaleX: scale,
          scaleY: scale,
        );
    }
  }

  /// 将屏幕坐标映射到远端桌面坐标，考虑当前适配模式下的绘制矩形。
  Offset? _mapToDesktop(Offset local, Size viewport, SessionSnapshot snap) {
    if (snap.width <= 0 || snap.height <= 0) return null;
    final geometry =
        _geometryFor(viewport, snap.width.toDouble(), snap.height.toDouble());
    return geometry.toDesktop(
        local, snap.width.toDouble(), snap.height.toDouble());
  }

  Offset _averageTouchPosition() {
    var sum = Offset.zero;
    for (final position in _touchPointers.values) {
      sum += position;
    }
    return sum / _touchPointers.length.toDouble();
  }

  void _handleRawPointerDown(PointerDownEvent event) {
    if (event.kind != PointerDeviceKind.touch) return;
    _touchPointers[event.pointer] = event.position;
    if (_touchPointers.length >= 2) {
      _multiTouchScrollUsed = true;
      _twoFingerCenter = _averageTouchPosition();
      _scrollAccumX = 0;
      _scrollAccumY = 0;
    }
  }

  void _handleRawPointerMove(PointerMoveEvent event) {
    if (event.kind != PointerDeviceKind.touch) return;
    if (!_touchPointers.containsKey(event.pointer)) return;
    _touchPointers[event.pointer] = event.position;
    if (_touchPointers.length < 2) {
      _twoFingerCenter = null;
      return;
    }
    final center = _averageTouchPosition();
    final previous = _twoFingerCenter;
    _twoFingerCenter = center;
    if (previous == null) return;
    final id = _sessionId;
    if (id == null) return;
    final delta = center - previous;
    _scrollAccumX += -delta.dx;
    _scrollAccumY += -delta.dy;
    const threshold = 26.0;
    var scrollX = 0;
    var scrollY = 0;
    while (_scrollAccumY >= threshold && scrollY < 3) {
      _scrollAccumY -= threshold;
      scrollY += 1;
    }
    while (_scrollAccumY <= -threshold && scrollY > -3) {
      _scrollAccumY += threshold;
      scrollY -= 1;
    }
    while (_scrollAccumX >= threshold && scrollX < 3) {
      _scrollAccumX -= threshold;
      scrollX += 1;
    }
    while (_scrollAccumX <= -threshold && scrollX > -3) {
      _scrollAccumX += threshold;
      scrollX -= 1;
    }
    for (var i = 0; i < scrollX.abs(); i++) {
      widget.bridge.sendScroll(id, scrollX.isNegative ? -1 : 1, 0);
    }
    for (var i = 0; i < scrollY.abs(); i++) {
      widget.bridge.sendScroll(id, 0, scrollY.isNegative ? -1 : 1);
    }
  }

  void _handleRawPointerUp(int pointer) {
    _touchPointers.remove(pointer);
    if (_touchPointers.length < 2) {
      _twoFingerCenter = null;
      _scrollAccumX = 0;
      _scrollAccumY = 0;
    }
    if (_touchPointers.isEmpty) {
      _multiTouchScrollUsed = false;
    }
  }

  void _handlePanStart(DragStartDetails details, Size viewport) {
    final id = _sessionId;
    final snap = _snapshot;
    if (id == null || snap == null) return;
    _keyboardFocus.requestFocus();
    if (_touchPointers.length >= 2 || _multiTouchScrollUsed) return;
    if (_trackpadMode) return;
    final mapped = _mapToDesktop(details.localPosition, viewport, snap);
    if (mapped == null) return;
    _cursor = mapped;
    _syncCursorNotifier();
    _holdingPointer = true;
    widget.bridge
        .sendPointerButton(id, 0, true, _cursor.dx.round(), _cursor.dy.round());
  }

  void _handlePanUpdate(DragUpdateDetails details, Size viewport) {
    final id = _sessionId;
    final snap = _snapshot;
    if (id == null || snap == null) return;
    _keyboardFocus.requestFocus();
    if (_touchPointers.length >= 2 || _multiTouchScrollUsed) return;

    if (_trackpadMode) {
      final nx =
          (_cursor.dx + details.delta.dx * 1.5).clamp(0.0, snap.width - 1.0);
      final ny =
          (_cursor.dy + details.delta.dy * 1.5).clamp(0.0, snap.height - 1.0);
      _cursor = Offset(nx, ny);
    } else {
      final mapped = _mapToDesktop(details.localPosition, viewport, snap);
      if (mapped == null) return;
      _cursor = mapped;
    }
    _syncCursorNotifier();
    widget.bridge.sendPointerMove(id, _cursor.dx.round(), _cursor.dy.round());
  }

  void _handlePanEnd() {
    if (!_holdingPointer) return;
    _holdingPointer = false;
    final id = _sessionId;
    if (id == null) return;
    widget.bridge.sendPointerButton(
      id,
      0,
      false,
      _cursor.dx.round(),
      _cursor.dy.round(),
    );
  }

  void _handleTapAt(int button, Offset local, Size viewport) {
    final id = _sessionId;
    if (id == null) return;
    _keyboardFocus.requestFocus();
    if (_multiTouchScrollUsed) return;
    final snap = _snapshot;
    if (!_trackpadMode && snap != null) {
      final mapped = _mapToDesktop(local, viewport, snap);
      if (mapped != null) {
        _cursor = mapped;
        _syncCursorNotifier();
      }
    }
    final x = _cursor.dx.round();
    final y = _cursor.dy.round();
    widget.bridge.sendPointerButton(id, button, true, x, y);
    widget.bridge.sendPointerButton(id, button, false, x, y);
  }

  void _handlePointerSignal(PointerSignalEvent signal) {
    if (signal is! PointerScrollEvent) return;
    final id = _sessionId;
    if (id == null) return;
    final dx = signal.scrollDelta.dx.round();
    final dy = signal.scrollDelta.dy.round();
    if (dx == 0 && dy == 0) return;
    widget.bridge.sendScroll(id, dx, dy);
  }

  KeyEventResult _handleHardwareKeyEvent(FocusNode node, KeyEvent event) {
    final id = _sessionId;
    if (id == null) return KeyEventResult.ignored;
    if (event is KeyDownEvent) {
      if (_pressedPhysicalKeys.containsKey(event.physicalKey)) {
        return KeyEventResult.handled;
      }
      final keysym = keysymForCharacter(event.character) ??
          keysymForLogicalKey(event.logicalKey) ??
          keysymForLogicalKeyLabel(event.logicalKey.keyLabel);
      if (keysym == null) return KeyEventResult.ignored;
      _pressedPhysicalKeys[event.physicalKey] = keysym;
      widget.bridge.sendKey(id, keysym, 0, true);
      return KeyEventResult.handled;
    }
    if (event is KeyRepeatEvent) {
      return KeyEventResult.handled;
    }
    if (event is KeyUpEvent) {
      final keysym = _pressedPhysicalKeys.remove(event.physicalKey) ??
          keysymForLogicalKey(event.logicalKey);
      if (keysym == null) return KeyEventResult.ignored;
      widget.bridge.sendKey(id, keysym, 0, false);
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  void _showSnack(String message,
      {Duration duration = const Duration(seconds: 2)}) {
    final messenger = ScaffoldMessenger.maybeOf(context);
    if (messenger == null) return;
    messenger.removeCurrentSnackBar();
    messenger.showSnackBar(SnackBar(
      content: Text(message, maxLines: 2, overflow: TextOverflow.ellipsis),
      duration: duration,
    ));
  }

  Future<void> _handleRemoteClipboard(String text) async {
    try {
      await Clipboard.setData(ClipboardData(text: text));
    } catch (_) {
      // 平台剪贴板不可用时仍提示远端文本。
    }
    if (!mounted) return;
    _showSnack('远端剪贴板已同步：$text');
  }

  Future<void> _sendLocalClipboard() async {
    final id = _sessionId;
    if (id == null) return;
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    if (!mounted) return;
    final text = data?.text;
    if (text == null || text.isEmpty) {
      _showSnack('本地剪贴板为空');
      return;
    }
    try {
      await widget.bridge.sendClipboardText(id, text);
      if (!mounted) return;
      _showSnack('已发送剪贴板内容到远端（${text.length} 字符）');
    } catch (err) {
      if (!mounted) return;
      _showSnack('发送剪贴板失败：$err', duration: const Duration(seconds: 3));
    }
  }

  Future<void> _openSendTextDialog() async {
    _cancelControlsHideTimer();
    final text = await showDialog<String>(
      context: context,
      builder: (_) => const _SendTextDialog(),
    );
    if (!mounted) return;
    _scheduleControlsAutoHide();
    _keyboardFocus.requestFocus();
    if (text == null || text.isEmpty) return;
    await _sendLiteralText(text);
  }

  Future<void> _sendLiteralText(String text) async {
    final id = _sessionId;
    if (id == null) return;
    final unicodeAscii = widget.device.protocol == ProtocolKind.rdp;
    for (final keysym in textToKeysyms(text, unicodeAscii: unicodeAscii)) {
      await widget.bridge.sendKey(id, keysym, 0, true);
      await widget.bridge.sendKey(id, keysym, 0, false);
    }
  }

  void _sendWheel(int dx, int dy) {
    final id = _sessionId;
    if (id == null) return;
    for (var i = 0; i < 3; i++) {
      widget.bridge.sendScroll(id, dx, dy);
    }
    unawaited(HapticFeedback.selectionClick());
  }

  Future<void> _sendCombo(List<int> keys) async {
    final id = _sessionId;
    if (id == null) return;
    for (final keysym in keys) {
      await widget.bridge.sendKey(id, keysym, 0, true);
    }
    for (final keysym in keys.reversed) {
      await widget.bridge.sendKey(id, keysym, 0, false);
    }
    unawaited(HapticFeedback.selectionClick());
  }

  Future<void> _openShortcutsSheet() async {
    _cancelControlsHideTimer();
    await showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (ctx) => SafeArea(
        top: false,
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(20, 0, 20, 20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Text(
                '快捷键与滚轮',
                style: TextStyle(
                  color: AppColors.textPrimary,
                  fontSize: 17,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 4),
              const Text(
                '点击即可发送到远端；粘性修饰键在控制栏中切换',
                style: TextStyle(color: AppColors.textSecondary, fontSize: 12),
              ),
              const SizedBox(height: 14),
              const Text(
                '滚轮',
                style: TextStyle(color: AppColors.textSecondary, fontSize: 12),
              ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  _sheetAction(
                    icon: Icons.keyboard_arrow_up_rounded,
                    label: '向上滚动',
                    onTap: () => _sendWheel(0, -1),
                  ),
                  _sheetAction(
                    icon: Icons.keyboard_arrow_down_rounded,
                    label: '向下滚动',
                    onTap: () => _sendWheel(0, 1),
                  ),
                  _sheetAction(
                    icon: Icons.keyboard_arrow_left_rounded,
                    label: '向左滚动',
                    onTap: () => _sendWheel(-1, 0),
                  ),
                  _sheetAction(
                    icon: Icons.keyboard_arrow_right_rounded,
                    label: '向右滚动',
                    onTap: () => _sendWheel(1, 0),
                  ),
                ],
              ),
              const SizedBox(height: 16),
              const Text(
                '常用组合键',
                style: TextStyle(color: AppColors.textSecondary, fontSize: 12),
              ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final shortcut in _shortcuts)
                    _sheetAction(
                      label: shortcut.label,
                      onTap: () => _sendCombo(shortcut.keys),
                    ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
    if (mounted) _scheduleControlsAutoHide();
  }

  Future<void> _openToolsSheet() async {
    _cancelControlsHideTimer();
    await showModalBottomSheet<void>(
      context: context,
      showDragHandle: true,
      isScrollControlled: true,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setSheetState) {
          final snap = _snapshot;
          return SafeArea(
            top: false,
            child: SingleChildScrollView(
              padding: const EdgeInsets.fromLTRB(20, 0, 20, 20),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  const Text(
                    '显示与布局',
                    style: TextStyle(
                      color: AppColors.textPrimary,
                      fontSize: 17,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  const SizedBox(height: 14),
                  const _SheetSectionTitle('桌面分辨率 / 显示器布局'),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      for (final preset in _resolutionPresets)
                        ChoiceChip(
                          label: Text(preset.label),
                          selected: snap?.width == preset.width &&
                              snap?.height == preset.height,
                          showCheckmark: false,
                          onSelected: (_) {
                            Navigator.of(ctx).pop();
                            unawaited(
                                _setResolution(preset.width, preset.height));
                          },
                        ),
                    ],
                  ),
                  const SizedBox(height: 18),
                  const _SheetSectionTitle('屏幕适配'),
                  const SizedBox(height: 8),
                  SegmentedButton<_DisplayFit>(
                    showSelectedIcon: false,
                    segments: [
                      for (final mode in _DisplayFit.values)
                        ButtonSegment(
                          value: mode,
                          icon: Icon(mode.icon, size: 17),
                          label: Text(mode.label),
                        ),
                    ],
                    selected: {_fitMode},
                    onSelectionChanged: (selection) {
                      if (selection.isEmpty) return;
                      setState(() => _fitMode = selection.first);
                      _scheduleViewportReDecode();
                      setSheetState(() {});
                    },
                  ),
                  const SizedBox(height: 18),
                  const _SheetSectionTitle('屏幕方向'),
                  const SizedBox(height: 8),
                  SegmentedButton<bool>(
                    showSelectedIcon: false,
                    segments: const [
                      ButtonSegment(
                        value: false,
                        icon: Icon(Icons.screen_rotation_rounded, size: 17),
                        label: Text('自动旋转'),
                      ),
                      ButtonSegment(
                        value: true,
                        icon:
                            Icon(Icons.screen_lock_landscape_rounded, size: 17),
                        label: Text('锁定横屏'),
                      ),
                    ],
                    selected: {_forceLandscape},
                    onSelectionChanged: (selection) {
                      if (selection.isEmpty) return;
                      setSheetState(() {});
                      unawaited(_toggleOrientation(selection.first));
                    },
                  ),
                  const SizedBox(height: 18),
                  const _SheetSectionTitle('鼠标操作'),
                  const SizedBox(height: 8),
                  SegmentedButton<bool>(
                    showSelectedIcon: false,
                    segments: const [
                      ButtonSegment(
                        value: false,
                        icon: Icon(Icons.ads_click_rounded, size: 17),
                        label: Text('直触'),
                      ),
                      ButtonSegment(
                        value: true,
                        icon: Icon(Icons.touch_app_rounded, size: 17),
                        label: Text('触控板'),
                      ),
                    ],
                    selected: {_trackpadMode},
                    onSelectionChanged: (selection) {
                      if (selection.isEmpty) return;
                      setState(() => _trackpadMode = selection.first);
                      setSheetState(() {});
                    },
                  ),
                  const SizedBox(height: 18),
                  const Divider(),
                  ListTile(
                    contentPadding: EdgeInsets.zero,
                    leading: const Icon(Icons.content_paste_go_outlined),
                    title: const Text('发送本地剪贴板到远端'),
                    onTap: () {
                      Navigator.of(ctx).pop();
                      unawaited(_sendLocalClipboard());
                    },
                  ),
                  ListTile(
                    contentPadding: EdgeInsets.zero,
                    leading: const Icon(Icons.refresh_rounded),
                    title: const Text('重新连接'),
                    onTap: () {
                      Navigator.of(ctx).pop();
                      unawaited(_reconnect());
                    },
                  ),
                ],
              ),
            ),
          );
        },
      ),
    );
    if (mounted) _scheduleControlsAutoHide();
  }

  @override
  void dispose() {
    _cancelControlsHideTimer();
    _stopPolling();
    _releaseAllModifiers();
    final id = _sessionId;
    if (id != null && _pressedPhysicalKeys.isNotEmpty) {
      for (final keysym in _pressedPhysicalKeys.values) {
        widget.bridge.sendKey(id, keysym, 0, false);
      }
    }
    _pressedPhysicalKeys.clear();
    _keyboardFocus.dispose();
    final player = _audioPlayer;
    _audioPlayer = null;
    if (player != null) {
      unawaited(player.close());
    }
    if (id != null) {
      widget.bridge.detachExternalTexture(id);
      widget.bridge.closeSession(id);
    }
    _audioQueue.clear();
    _audioPumpRunning = false;
    _frameImageNotifier.dispose();
    _cursorNotifier.dispose();
    _frameImage?.dispose();
    _frameImage = null;
    _hasFrameImage = false;
    _frameBuffer = null;
    _frameDirty = false;
    _cursorBitmap?.dispose();
    _cursorBitmap = null;
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    SystemChrome.setPreferredOrientations(const []);
    unawaited(_setKeepScreenOn(false));
    super.dispose();
  }

  Widget _keyPill(String label, int keysym) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 2),
      child: InkWell(
        borderRadius: BorderRadius.circular(8),
        onTap: () {
          final id = _sessionId;
          if (id == null) return;
          widget.bridge.sendKey(id, keysym, 0, true);
          widget.bridge.sendKey(id, keysym, 0, false);
        },
        child: Container(
          constraints: const BoxConstraints(minWidth: 34, minHeight: 28),
          alignment: Alignment.center,
          padding: const EdgeInsets.symmetric(horizontal: 8),
          decoration: BoxDecoration(
            color: Colors.white.withValues(alpha: 0.08),
            borderRadius: BorderRadius.circular(8),
          ),
          child: Text(
            label,
            style: const TextStyle(
              color: Colors.white,
              fontSize: 12,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
      ),
    );
  }

  Widget _stickyPill(String label, int keysym) {
    final active = _heldModifiers.contains(keysym);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 2),
      child: InkWell(
        borderRadius: BorderRadius.circular(8),
        onTap: () => _toggleModifier(keysym),
        child: Container(
          constraints: const BoxConstraints(minWidth: 40, minHeight: 28),
          alignment: Alignment.center,
          padding: const EdgeInsets.symmetric(horizontal: 9),
          decoration: BoxDecoration(
            color: active
                ? AppColors.primary
                : Colors.white.withValues(alpha: 0.08),
            borderRadius: BorderRadius.circular(8),
            border: active
                ? Border.all(color: Colors.white.withValues(alpha: 0.4))
                : null,
          ),
          child: Text(
            label,
            style: const TextStyle(
              color: Colors.white,
              fontSize: 12,
              fontWeight: FontWeight.w600,
            ),
          ),
        ),
      ),
    );
  }

  Widget _dockDivider() => Container(
        width: 1,
        height: 16,
        margin: const EdgeInsets.symmetric(horizontal: 6),
        color: Colors.white.withValues(alpha: 0.12),
      );

  Widget _sheetAction({
    IconData? icon,
    required String label,
    required VoidCallback onTap,
  }) {
    return Material(
      color: AppColors.surfaceHigh,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(12),
        side: const BorderSide(color: AppColors.border),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (icon != null) ...[
                Icon(icon, size: 16, color: AppColors.textSecondary),
                const SizedBox(width: 4),
              ],
              Text(
                label,
                style: const TextStyle(
                  color: AppColors.textPrimary,
                  fontSize: 12.5,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildTopBar(BuildContext context) {
    final connected = _snapshot?.connected ?? false;
    final dotColor = _disconnectReason != null
        ? AppColors.danger
        : connected
            ? AppColors.accent
            : AppColors.warning;
    return SafeArea(
      bottom: false,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(8, 6, 8, 0),
        child: Material(
          color: Colors.black.withValues(alpha: 0.55),
          borderRadius: BorderRadius.circular(16),
          clipBehavior: Clip.antiAlias,
          child: SizedBox(
            height: 52,
            child: Row(
              children: [
                IconButton(
                  tooltip: '返回',
                  onPressed: () => Navigator.of(context).maybePop(),
                  icon: const Icon(Icons.arrow_back_ios_new_rounded, size: 18),
                  color: Colors.white,
                ),
                Container(
                  width: 8,
                  height: 8,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    color: dotColor,
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        widget.device.name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: 14,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      const SizedBox(height: 1),
                      Text(
                        '${widget.device.protocol.displayName} · ${widget.device.host}:${widget.device.port}',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: Colors.white54,
                          fontSize: 11,
                        ),
                      ),
                    ],
                  ),
                ),
                IconButton(
                  key: const Key('session-send-text'),
                  tooltip: '发送文本（软键盘/输入法）',
                  icon: const Icon(Icons.keyboard_alt_outlined),
                  color: Colors.white,
                  onPressed: _openSendTextDialog,
                ),
                IconButton(
                  key: const Key('session-send-clipboard'),
                  tooltip: '发送本地剪贴板到远端',
                  icon: const Icon(Icons.content_paste_go_outlined),
                  color: Colors.white,
                  onPressed: _sendLocalClipboard,
                ),
                if (_fullscreen)
                  IconButton(
                    key: const Key('session-fullscreen-exit'),
                    tooltip: '退出全屏',
                    icon: const Icon(Icons.fullscreen_exit_rounded),
                    color: Colors.white,
                    onPressed: _exitFullscreen,
                  ),
                IconButton(
                  tooltip: '显示与布局',
                  icon: const Icon(Icons.tune_rounded),
                  color: Colors.white,
                  onPressed: _openToolsSheet,
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildModifierBar() {
    return Material(
      color: Colors.black.withValues(alpha: 0.5),
      borderRadius: BorderRadius.circular(12),
      clipBehavior: Clip.antiAlias,
      child: SizedBox(
        height: 38,
        child: SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          padding: const EdgeInsets.symmetric(horizontal: 6),
          child: Row(
            children: [
              _keyPill('Esc', 0xFF1B),
              _dockDivider(),
              _stickyPill('Ctrl', 0xFFE3),
              _stickyPill('Alt', 0xFFE9),
              _stickyPill('Win', 0xFFEB),
              _stickyPill('Shift', 0xFFE1),
              _dockDivider(),
              _keyPill('Tab', 0xFF09),
              _keyPill('←', 0xFF51),
              _keyPill('↑', 0xFF52),
              _keyPill('↓', 0xFF54),
              _keyPill('→', 0xFF53),
              _dockDivider(),
              _keyPill('Del', 0xFFFF),
              _keyPill('Enter', 0xFF0D),
            ],
          ),
        ),
      ),
    );
  }

  Widget _dockAction({
    required IconData icon,
    required String label,
    required VoidCallback onTap,
    bool active = false,
  }) {
    return InkWell(
      borderRadius: BorderRadius.circular(12),
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 4, horizontal: 2),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              icon,
              size: 21,
              color: active ? AppColors.primary : Colors.white,
            ),
            const SizedBox(height: 3),
            Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                color: active ? AppColors.primary : Colors.white70,
                fontSize: 10.5,
                fontWeight: FontWeight.w500,
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildMainDock() {
    return Material(
      color: Colors.black.withValues(alpha: 0.55),
      borderRadius: BorderRadius.circular(16),
      clipBehavior: Clip.antiAlias,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 6),
        child: Row(
          children: [
            Expanded(
              child: _dockAction(
                icon: _trackpadMode
                    ? Icons.touch_app_rounded
                    : Icons.ads_click_rounded,
                label: _trackpadMode ? '触控板' : '直触',
                onTap: _togglePointerMode,
              ),
            ),
            Expanded(
              child: _dockAction(
                icon: _fitMode.icon,
                label: '显示·${_fitMode.label}',
                onTap: _cycleFitMode,
              ),
            ),
            Expanded(
              child: _dockAction(
                icon: _forceLandscape
                    ? Icons.screen_lock_landscape_rounded
                    : Icons.screen_rotation_rounded,
                label: _forceLandscape ? '横屏中' : '横屏',
                active: _forceLandscape,
                onTap: () => unawaited(_toggleOrientation()),
              ),
            ),
            Expanded(
              child: _dockAction(
                icon: _fullscreen
                    ? Icons.fullscreen_exit_rounded
                    : Icons.fullscreen_rounded,
                label: _fullscreen ? '退出全屏' : '全屏',
                active: _fullscreen,
                onTap: _toggleFullscreen,
              ),
            ),
            Expanded(
              child: _dockAction(
                icon: Icons.bolt_rounded,
                label: '快捷键',
                onTap: _openShortcutsSheet,
              ),
            ),
            Expanded(
              child: _dockAction(
                icon: Icons.grid_view_rounded,
                label: '更多',
                onTap: _openToolsSheet,
              ),
            ),
            InkWell(
              borderRadius: BorderRadius.circular(10),
              onTap: () => setState(() => _dockExpanded = false),
              child: const SizedBox(
                width: 26,
                height: 44,
                child: Icon(
                  Icons.keyboard_arrow_down_rounded,
                  color: Colors.white54,
                  size: 20,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _collapsedDockPill() {
    return Material(
      color: Colors.black.withValues(alpha: 0.6),
      shape: const StadiumBorder(side: BorderSide(color: Colors.white24)),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: () => setState(() => _dockExpanded = true),
        child: const Padding(
          padding: EdgeInsets.symmetric(horizontal: 14, vertical: 10),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                Icons.keyboard_arrow_up_rounded,
                color: Colors.white,
                size: 18,
              ),
              SizedBox(width: 4),
              Text(
                '控制栏',
                style: TextStyle(
                  color: Colors.white,
                  fontSize: 12,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildControlsHandle() {
    return SafeArea(
      left: false,
      top: false,
      child: Padding(
        padding: const EdgeInsets.only(right: 0),
        child: Material(
          color: Colors.black.withValues(alpha: 0.42),
          borderRadius: const BorderRadius.horizontal(
            left: Radius.circular(18),
          ),
          clipBehavior: Clip.antiAlias,
          child: Tooltip(
            message: '显示工具栏',
            child: InkWell(
              key: const Key('session-controls-handle'),
              onTap: _revealControls,
              child: const SizedBox(
                width: 32,
                height: 72,
                child: Icon(
                  Icons.chevron_left_rounded,
                  color: Colors.white70,
                  size: 20,
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildBottomDock(BuildContext context) {
    return Container(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [
            Colors.transparent,
            Colors.black.withValues(alpha: 0.78),
          ],
        ),
      ),
      child: SafeArea(
        top: false,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(10, 18, 10, 8),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (_dockExpanded) ...[
                _buildModifierBar(),
                const SizedBox(height: 8),
                _buildMainDock(),
              ] else
                Align(
                  alignment: Alignment.centerRight,
                  child: _collapsedDockPill(),
                ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildCursorOverlay(
    _CursorSnapshot cursor,
    _ViewportGeometry geometry,
    double desktopWidth,
    double desktopHeight,
  ) {
    final position =
        geometry.fromDesktop(cursor.position, desktopWidth, desktopHeight);
    final bitmap = cursor.bitmap;
    if (bitmap != null) {
      final scale = math.max(math.min(geometry.scaleX, geometry.scaleY), 0.75);
      final width = cursor.bitmapWidth * scale;
      final height = cursor.bitmapHeight * scale;
      return Positioned(
        left: position.dx - cursor.hotspotX * scale,
        top: position.dy - cursor.hotspotY * scale,
        width: width,
        height: height,
        child: IgnorePointer(
          child: RawImage(
            image: bitmap,
            fit: BoxFit.fill,
            filterQuality: FilterQuality.medium,
          ),
        ),
      );
    }
    return Positioned(
      left: position.dx - 1,
      top: position.dy - 1,
      child: const IgnorePointer(
        child: CustomPaint(
          size: Size(20, 28),
          painter: _ArrowCursorPainter(),
        ),
      ),
    );
  }

  Widget _buildConnectingOverlay() {
    final connected = _snapshot?.connected ?? false;
    final busy = !connected && !_handlingCertificate;
    return IgnorePointer(
      child: Center(
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 32),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (busy)
                const SizedBox(
                  width: 30,
                  height: 30,
                  child: CircularProgressIndicator(
                    strokeWidth: 2.4,
                    color: AppColors.primary,
                  ),
                )
              else
                Icon(
                  connected
                      ? Icons.check_circle_outline_rounded
                      : Icons.verified_user_outlined,
                  color: connected ? AppColors.accent : AppColors.primary,
                  size: 30,
                ),
              const SizedBox(height: 14),
              Text(
                _status,
                style: const TextStyle(
                  color: Colors.white,
                  fontSize: 16,
                  fontWeight: FontWeight.w600,
                ),
                textAlign: TextAlign.center,
              ),
              const SizedBox(height: 6),
              Text(
                '${widget.device.protocol.displayName} · ${widget.device.host}:${widget.device.port}',
                style: const TextStyle(color: Colors.white54, fontSize: 12),
                textAlign: TextAlign.center,
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildDisconnectedOverlay() {
    return ColoredBox(
      color: Colors.black.withValues(alpha: 0.72),
      child: Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 420),
          child: Container(
            margin: const EdgeInsets.symmetric(horizontal: 24),
            padding: const EdgeInsets.all(20),
            decoration: BoxDecoration(
              color: AppColors.surface,
              borderRadius: BorderRadius.circular(20),
              border: Border.all(color: AppColors.border),
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: 52,
                  height: 52,
                  decoration: BoxDecoration(
                    color: AppColors.danger.withValues(alpha: 0.14),
                    shape: BoxShape.circle,
                  ),
                  child: const Icon(
                    Icons.wifi_off_rounded,
                    color: AppColors.danger,
                    size: 26,
                  ),
                ),
                const SizedBox(height: 12),
                Text(
                  _status,
                  style: const TextStyle(
                    color: AppColors.textPrimary,
                    fontSize: 16,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 8),
                ConstrainedBox(
                  constraints: const BoxConstraints(maxHeight: 170),
                  child: SingleChildScrollView(
                    child: SelectableText(
                      _disconnectReason!,
                      textAlign: TextAlign.center,
                      style: const TextStyle(
                        color: AppColors.danger,
                        fontSize: 12.5,
                        height: 1.4,
                      ),
                    ),
                  ),
                ),
                const SizedBox(height: 16),
                Row(
                  mainAxisAlignment: MainAxisAlignment.center,
                  children: [
                    OutlinedButton(
                      onPressed: () => Navigator.of(context).maybePop(),
                      child: const Text('返回'),
                    ),
                    const SizedBox(width: 10),
                    FilledButton.icon(
                      onPressed: _reconnect,
                      icon: const Icon(Icons.refresh_rounded, size: 18),
                      label: const Text('重新连接'),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildViewportContent(
    Size viewport,
    SessionSnapshot? snap,
    int? textureId,
  ) {
    final desktopWidth = (snap != null && snap.width > 0)
        ? snap.width.toDouble()
        : (_frameBufferWidth > 0
            ? _frameBufferWidth.toDouble()
            : (_frameImage?.width.toDouble() ?? 0));
    final desktopHeight = (snap != null && snap.height > 0)
        ? snap.height.toDouble()
        : (_frameBufferHeight > 0
            ? _frameBufferHeight.toDouble()
            : (_frameImage?.height.toDouble() ?? 0));
    final geometry = _geometryFor(viewport, desktopWidth, desktopHeight);
    final hasSurface = textureId != null || _frameImage != null;
    return ClipRect(
      child: Stack(
        fit: StackFit.expand,
        children: [
          const ColoredBox(color: Color(0xFF05070A)),
          if (textureId != null)
            Positioned.fromRect(
              rect: geometry.rect,
              child: Texture(textureId: textureId),
            )
          else
            Positioned.fill(
              child: ValueListenableBuilder<ui.Image?>(
                valueListenable: _frameImageNotifier,
                builder: (_, image, __) {
                  if (image == null) return const SizedBox.shrink();
                  return Stack(
                    fit: StackFit.expand,
                    children: [
                      Positioned.fromRect(
                        rect: geometry.rect,
                        child: RawImage(
                          image: image,
                          fit: BoxFit.fill,
                          filterQuality: FilterQuality.low,
                        ),
                      ),
                    ],
                  );
                },
              ),
            ),
          if (hasSurface &&
              _disconnectReason == null &&
              desktopWidth > 0 &&
              desktopHeight > 0)
            Positioned.fill(
              child: ValueListenableBuilder<_CursorSnapshot>(
                valueListenable: _cursorNotifier,
                builder: (_, cursor, __) {
                  if (!cursor.visible) return const SizedBox.shrink();
                  return Stack(
                    fit: StackFit.expand,
                    children: [
                      _buildCursorOverlay(
                        cursor,
                        geometry,
                        desktopWidth,
                        desktopHeight,
                      ),
                    ],
                  );
                },
              ),
            ),
          if (_disconnectReason != null)
            Positioned.fill(child: _buildDisconnectedOverlay())
          else if (!hasSurface)
            Positioned.fill(child: _buildConnectingOverlay()),
        ],
      ),
    );
  }

  Widget _buildRemoteArea(SessionSnapshot? snap) {
    final textureId = snap?.textureId;
    return LayoutBuilder(
      builder: (context, constraints) {
        final viewport = Size(constraints.maxWidth, constraints.maxHeight);
        final dpr = MediaQuery.maybeOf(context)?.devicePixelRatio ?? 1.0;
        if (_viewportSize != viewport || _devicePixelRatio != dpr) {
          _viewportSize = viewport;
          _devicePixelRatio = dpr;
          _scheduleViewportReDecode();
        }
        return Listener(
          onPointerSignal: _handlePointerSignal,
          onPointerDown: _handleRawPointerDown,
          onPointerMove: _handleRawPointerMove,
          onPointerUp: (event) => _handleRawPointerUp(event.pointer),
          onPointerCancel: (event) => _handleRawPointerUp(event.pointer),
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            dragStartBehavior: DragStartBehavior.down,
            onPanStart: (details) => _handlePanStart(details, viewport),
            onPanUpdate: (details) => _handlePanUpdate(details, viewport),
            onPanEnd: (_) => _handlePanEnd(),
            onPanCancel: _handlePanEnd,
            onTapUp: (details) =>
                _handleTapAt(0, details.localPosition, viewport),
            onSecondaryTapUp: (details) =>
                _handleTapAt(2, details.localPosition, viewport),
            onLongPressStart: (details) =>
                _handleTapAt(2, details.localPosition, viewport),
            child: _buildViewportContent(viewport, snap, textureId),
          ),
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final snap = _snapshot;
    final controlsVisible = _controlsVisible;
    return PopScope(
      canPop: !_fullscreen,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop && _fullscreen) {
          _exitFullscreen();
        }
      },
      child: Focus(
        focusNode: _keyboardFocus,
        autofocus: true,
        onKeyEvent: _handleHardwareKeyEvent,
        child: Scaffold(
          backgroundColor: Colors.black,
          body: Stack(
            fit: StackFit.expand,
            children: [
              Positioned.fill(child: _buildRemoteArea(snap)),
              Positioned(
                left: 0,
                right: 0,
                top: 0,
                child: IgnorePointer(
                  ignoring: !controlsVisible,
                  child: AnimatedSlide(
                    key: const Key('session-top-bar'),
                    offset:
                        controlsVisible ? Offset.zero : const Offset(0, -1.2),
                    duration: const Duration(milliseconds: 200),
                    curve: Curves.easeOutCubic,
                    child: AnimatedOpacity(
                      opacity: controlsVisible ? 1 : 0,
                      duration: const Duration(milliseconds: 160),
                      child: Listener(
                        onPointerDown: (_) => _handleControlsInteraction(),
                        child: _buildTopBar(context),
                      ),
                    ),
                  ),
                ),
              ),
              Positioned(
                left: 0,
                right: 0,
                bottom: 0,
                child: IgnorePointer(
                  ignoring: !controlsVisible,
                  child: AnimatedSlide(
                    key: const Key('session-bottom-dock'),
                    offset:
                        controlsVisible ? Offset.zero : const Offset(0, 1.2),
                    duration: const Duration(milliseconds: 200),
                    curve: Curves.easeOutCubic,
                    child: AnimatedOpacity(
                      opacity: controlsVisible ? 1 : 0,
                      duration: const Duration(milliseconds: 160),
                      child: Listener(
                        onPointerDown: (_) => _handleControlsInteraction(),
                        child: _buildBottomDock(context),
                      ),
                    ),
                  ),
                ),
              ),
              if (_fullscreen && !controlsVisible)
                Align(
                  alignment: Alignment.centerRight,
                  child: _buildControlsHandle(),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _SheetSectionTitle extends StatelessWidget {
  const _SheetSectionTitle(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    return Text(
      text,
      style: const TextStyle(
        color: AppColors.textSecondary,
        fontSize: 12,
        fontWeight: FontWeight.w600,
      ),
    );
  }
}

class _ArrowCursorPainter extends CustomPainter {
  const _ArrowCursorPainter();

  @override
  void paint(Canvas canvas, Size size) {
    final sx = size.width / 20.0;
    final sy = size.height / 28.0;
    final path = Path()
      ..moveTo(1 * sx, 1 * sy)
      ..lineTo(1 * sx, 21 * sy)
      ..lineTo(6 * sx, 16.5 * sy)
      ..lineTo(9.5 * sx, 24.5 * sy)
      ..lineTo(13 * sx, 23 * sy)
      ..lineTo(9.5 * sx, 15.5 * sy)
      ..lineTo(15.5 * sx, 15.5 * sy)
      ..close();
    canvas.drawShadow(path, Colors.black, 3, false);
    canvas.drawPath(
      path,
      Paint()
        ..color = Colors.white
        ..style = PaintingStyle.fill,
    );
    canvas.drawPath(
      path,
      Paint()
        ..color = Colors.black
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.4
        ..strokeJoin = StrokeJoin.round,
    );
  }

  @override
  bool shouldRepaint(covariant _ArrowCursorPainter oldDelegate) => false;
}

class _ConnectDialog extends StatefulWidget {
  const _ConnectDialog({required this.device});

  final RemoteDevice device;

  @override
  State<_ConnectDialog> createState() => _ConnectDialogState();
}

class _ConnectDialogState extends State<_ConnectDialog> {
  late final TextEditingController _userCtrl =
      TextEditingController(text: widget.device.username ?? '');
  final TextEditingController _passwordCtrl = TextEditingController();
  final TextEditingController _pinCtrl = TextEditingController();
  bool _obscurePassword = true;

  @override
  void dispose() {
    _userCtrl.dispose();
    _passwordCtrl.dispose();
    _pinCtrl.dispose();
    super.dispose();
  }

  void _submit() {
    Navigator.of(context).pop(
      _ConnectCredentials(
        username: _userCtrl.text.trim(),
        password: _passwordCtrl.text,
        pin: _pinCtrl.text.trim(),
      ),
    );
  }

  IconData _protocolIcon(ProtocolKind kind) => switch (kind) {
        ProtocolKind.appleScreenSharing => Icons.laptop_mac,
        ProtocolKind.rdp => Icons.desktop_windows,
        ProtocolKind.vnc => Icons.monitor,
        ProtocolKind.ssh => Icons.terminal,
      };

  @override
  Widget build(BuildContext context) {
    final device = widget.device;
    return AlertDialog(
      title: Row(
        children: [
          Container(
            width: 36,
            height: 36,
            decoration: BoxDecoration(
              color: AppColors.primary.withValues(alpha: 0.16),
              borderRadius: BorderRadius.circular(10),
            ),
            child: Icon(
              _protocolIcon(device.protocol),
              color: AppColors.primary,
              size: 20,
            ),
          ),
          const SizedBox(width: 10),
          Expanded(child: Text('连接 ${device.name}')),
        ],
      ),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Container(
              width: double.infinity,
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
              decoration: BoxDecoration(
                color: AppColors.surfaceHigh,
                borderRadius: BorderRadius.circular(12),
                border: Border.all(color: AppColors.border),
              ),
              child: Row(
                children: [
                  const Icon(
                    Icons.lan_outlined,
                    size: 15,
                    color: AppColors.textSecondary,
                  ),
                  const SizedBox(width: 6),
                  Expanded(
                    child: Text(
                      '${device.host}:${device.port} · ${device.protocol.displayName}',
                      style: const TextStyle(
                        color: AppColors.textSecondary,
                        fontSize: 12.5,
                      ),
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(height: 14),
            TextField(
              key: const Key('session-username'),
              controller: _userCtrl,
              autocorrect: false,
              enableSuggestions: false,
              autofocus: _userCtrl.text.trim().isEmpty,
              decoration: const InputDecoration(
                labelText: '用户名',
                hintText: '如 用户名 或 计算机名\\用户名',
                prefixIcon: Icon(
                  Icons.person_outline_rounded,
                  size: 20,
                  color: AppColors.textTertiary,
                ),
              ),
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('session-password'),
              controller: _passwordCtrl,
              obscureText: _obscurePassword,
              autocorrect: false,
              enableSuggestions: false,
              autofocus: _userCtrl.text.trim().isNotEmpty,
              decoration: InputDecoration(
                labelText: '密码（仅驻留内存，不落盘）',
                hintText: '留空则读取环境变量',
                prefixIcon: const Icon(
                  Icons.lock_outline_rounded,
                  size: 20,
                  color: AppColors.textTertiary,
                ),
                suffixIcon: IconButton(
                  tooltip: _obscurePassword ? '显示密码' : '隐藏密码',
                  icon: Icon(
                    _obscurePassword
                        ? Icons.visibility_outlined
                        : Icons.visibility_off_outlined,
                    size: 20,
                  ),
                  onPressed: () =>
                      setState(() => _obscurePassword = !_obscurePassword),
                ),
              ),
              onSubmitted: (_) => _submit(),
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('session-pin'),
              controller: _pinCtrl,
              autocorrect: false,
              enableSuggestions: false,
              decoration: const InputDecoration(
                labelText: 'TLS 证书 SHA-256 指纹（可选）',
                hintText: '64 位十六进制；留空则使用 TOFU 校验',
                prefixIcon: Icon(
                  Icons.verified_user_outlined,
                  size: 20,
                  color: AppColors.textTertiary,
                ),
              ),
              onSubmitted: (_) => _submit(),
            ),
          ],
        ),
      ),
      actions: [
        TextButton(
          key: const Key('session-cancel'),
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('取消'),
        ),
        FilledButton(
          key: const Key('session-connect'),
          onPressed: _submit,
          child: const Text('连接'),
        ),
      ],
    );
  }
}

class _SendTextDialog extends StatefulWidget {
  const _SendTextDialog();

  @override
  State<_SendTextDialog> createState() => _SendTextDialogState();
}

class _SendTextDialogState extends State<_SendTextDialog> {
  final TextEditingController _textCtrl = TextEditingController();

  @override
  void dispose() {
    _textCtrl.dispose();
    super.dispose();
  }

  void _submit() {
    Navigator.of(context).pop(_textCtrl.text);
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: const Row(
        children: [
          Icon(Icons.keyboard_alt_outlined, color: AppColors.primary),
          SizedBox(width: 8),
          Expanded(child: Text('发送文本到远端')),
        ],
      ),
      content: TextField(
        key: const Key('session-text-input'),
        controller: _textCtrl,
        autofocus: true,
        minLines: 1,
        maxLines: 4,
        decoration: const InputDecoration(
          hintText: '输入或粘贴文本（支持中文/输入法），发送时逐字转发',
        ),
      ),
      actions: [
        TextButton(
          key: const Key('session-text-cancel'),
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('取消'),
        ),
        FilledButton(
          key: const Key('session-text-send'),
          onPressed: _submit,
          child: const Text('发送'),
        ),
      ],
    );
  }
}
