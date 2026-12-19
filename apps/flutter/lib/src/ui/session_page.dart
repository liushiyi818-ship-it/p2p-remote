import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../bridge/pr_ffi_api.dart';
import '../models/device.dart';
import 'host_trust_dialog.dart';
import 'keysym.dart';

/// 远程会话页：
/// - 连接前收集内存态凭据（密码与可选 TLS 证书指纹，不落盘）并启动真实协议传输
/// - 轮询内核会话事件与快照（连接/认证/断开原因、远端桌面尺寸变化、主机证书 TOFU）
/// - 音频事件（PCM/音量/关闭）经 `AudioPlayerHandle` 播放，页面销毁时释放播放器
/// - 支持 `Texture(textureId: ...)` 零拷贝外部纹理渲染（Windows D3D11 / Android SurfaceTexture）
/// - 无外部纹理时将 `SessionEvent::Frame` / `SessionEvent::FramePatch` 的 RGBA8 远端帧合并后经 `decodeImageFromPixels` 解码并用 `RawImage` 显示
/// - 触控板模式 / 直触模式切换与手势坐标转发
/// - 硬件键盘按键（含修饰键/方向键/功能键）与滚轮转发、软键盘/输入法文本发送
/// - 剪贴板同步：远端文本自动写入本机剪贴板，本地剪贴板一键发送到远端
/// - 动态分辨率切换（`updateDisplay`）
/// - 粘性修饰键（Ctrl / Alt / Meta / Shift）与方向键工具栏
class SessionPage extends StatefulWidget {
  const SessionPage({
    super.key,
    required this.device,
    required this.bridge,
  });

  final RemoteDevice device;
  final PrFfiBridge bridge;

  @override
  State<SessionPage> createState() => _SessionPageState();
}

class _ConnectCredentials {
  const _ConnectCredentials({required this.password, required this.pin});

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
  bool _trackpadMode = true;
  Offset _cursor = const Offset(960, 540);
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
    WidgetsBinding.instance.addPostFrameCallback((_) => _initSession());
  }

  Future<void> _initSession() async {
    final credentials = _needsCredentials
        ? await showDialog<_ConnectCredentials>(
            context: context,
            barrierDismissible: false,
            builder: (_) => _ConnectDialog(device: widget.device),
          )
        : const _ConnectCredentials(password: '', pin: '');
    if (!mounted) return;
    if (credentials == null) {
      if (Navigator.of(context).canPop()) Navigator.of(context).pop();
      return;
    }
    _password = credentials.password.isEmpty ? null : credentials.password;
    final pin = credentials.pin.trim();
    _trustedPins = pin.isEmpty ? const [] : [pin];
    await _startSession();
  }

  Future<void> _startSession() async {
    try {
      final id = await widget.bridge.createSession(
        widget.device,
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
      _frameBuffer = null;
      _frameBufferWidth = 0;
      _frameBufferHeight = 0;
      _frameDirty = false;
      _frameGeneration += 1;
      _disposeImageAfterFrame(previousImage);
      _pressedPhysicalKeys.clear();
      _heldModifiers.clear();
      setState(() {
        _sessionId = id;
        _snapshot = list.where((s) => s.sessionId == id).firstOrNull;
        _status = '正在连接...';
        _disconnectReason = null;
      });
      _pollTimer?.cancel();
      _pollTimer = Timer.periodic(
        const Duration(milliseconds: 50),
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

  Future<void> _refreshSession() async {
    final id = _sessionId;
    if (id == null || _refreshing) return;
    _refreshing = true;
    try {
      final List<SessionEvent> events;
      final List<SessionSnapshot> snapshots;
      try {
        events = await widget.bridge.drainSessionEvents(id);
        snapshots = await widget.bridge.listSnapshots();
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
          case SessionAudioPcm(
              :final sampleRate,
              :final channels,
              :final timestamp,
              :final pcm
            ):
            audioEvents.add(
              SessionAudioPcm(
                sampleRate: sampleRate,
                channels: channels,
                timestamp: timestamp,
                pcm: pcm,
              ),
            );
          case SessionAudioVolume(:final left, :final right):
            audioEvents.add(SessionAudioVolume(left: left, right: right));
          case SessionAudioPitch(:final pitch):
            audioEvents.add(SessionAudioPitch(pitch: pitch));
          case SessionAudioClose():
            audioEvents.add(const SessionAudioClose());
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
      final changed = status != _status ||
          disconnectReason != _disconnectReason ||
          cursor != _cursor ||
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
          _cursor = cursor;
        });
      }
      if (stopPolling) _stopPolling();
      if (clipboard != null) {
        unawaited(_handleRemoteClipboard(clipboard));
      }
      if (frameDirty) {
        _scheduleFrameDecode();
      }
      if (audioEvents.isNotEmpty) {
        await _applyAudioEvents(audioEvents);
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
        final image = await _decodeFrame(width, height, buffer);
        if (!mounted) {
          image.dispose();
          return;
        }
        if (generation != _frameGeneration) {
          image.dispose();
          continue;
        }
        final previous = _frameImage;
        setState(() {
          _frameImage = image;
        });
        _disposeImageAfterFrame(previous);
      }
    } finally {
      _decodingFrame = false;
    }
  }

  void _disposeImageAfterFrame(ui.Image? image) {
    if (image == null) return;
    final binding = WidgetsBinding.instance;
    binding.addPostFrameCallback((_) => image.dispose());
    binding.scheduleFrame();
  }

  Future<ui.Image> _decodeFrame(int width, int height, Uint8List buffer) {
    final completer = Completer<ui.Image>();
    ui.decodeImageFromPixels(
      Uint8List.fromList(buffer),
      width,
      height,
      ui.PixelFormat.rgba8888,
      completer.complete,
    );
    return completer.future;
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
    final updated = await widget.bridge.updateDisplay(id, width, height, 60);
    if (!mounted) return;
    setState(() {
      _snapshot = updated;
      _cursor = Offset(width / 2, height / 2);
    });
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

  void _handlePanUpdate(DragUpdateDetails details, Size viewport) {
    final id = _sessionId;
    final snap = _snapshot;
    if (id == null || snap == null) return;
    _keyboardFocus.requestFocus();

    if (_trackpadMode) {
      final nx =
          (_cursor.dx + details.delta.dx * 1.5).clamp(0.0, snap.width - 1.0);
      final ny =
          (_cursor.dy + details.delta.dy * 1.5).clamp(0.0, snap.height - 1.0);
      _cursor = Offset(nx, ny);
    } else {
      final sx = viewport.width <= 1 ? 1.0 : snap.width / viewport.width;
      final sy = viewport.height <= 1 ? 1.0 : snap.height / viewport.height;
      _cursor = Offset(
        (details.localPosition.dx * sx).clamp(0.0, snap.width - 1.0),
        (details.localPosition.dy * sy).clamp(0.0, snap.height - 1.0),
      );
    }
    widget.bridge.sendPointerMove(id, _cursor.dx.round(), _cursor.dy.round());
  }

  void _handleTap(int button) {
    final id = _sessionId;
    if (id == null) return;
    _keyboardFocus.requestFocus();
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
    final text = await showDialog<String>(
      context: context,
      builder: (_) => const _SendTextDialog(),
    );
    if (!mounted) return;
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

  @override
  void dispose() {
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
    _frameImage?.dispose();
    _frameImage = null;
    _frameBuffer = null;
    _frameDirty = false;
    super.dispose();
  }

  Widget _modifierChip(String label, int keysym, {bool sticky = false}) {
    final selected = sticky && _heldModifiers.contains(keysym);
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 4),
      child: sticky
          ? FilterChip(
              label: Text(label),
              selected: selected,
              onSelected: (_) => _toggleModifier(keysym),
            )
          : ActionChip(
              label: Text(label),
              onPressed: () {
                final id = _sessionId;
                if (id == null) return;
                widget.bridge.sendKey(id, keysym, 0, true);
                widget.bridge.sendKey(id, keysym, 0, false);
              },
            ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final snap = _snapshot;
    final textureId = snap?.textureId;
    return Focus(
      focusNode: _keyboardFocus,
      autofocus: true,
      onKeyEvent: _handleHardwareKeyEvent,
      child: Scaffold(
        appBar: AppBar(
          title: Text('${widget.device.name} (${widget.device.host})'),
          actions: [
            IconButton(
              key: const Key('session-send-text'),
              tooltip: '发送文本（软键盘/输入法）',
              icon: const Icon(Icons.keyboard),
              onPressed: _openSendTextDialog,
            ),
            IconButton(
              key: const Key('session-send-clipboard'),
              tooltip: '发送本地剪贴板到远端',
              icon: const Icon(Icons.content_paste),
              onPressed: _sendLocalClipboard,
            ),
            PopupMenuButton<(int, int)>(
              tooltip: '切换分辨率',
              icon: const Icon(Icons.aspect_ratio),
              onSelected: (res) => _setResolution(res.$1, res.$2),
              itemBuilder: (_) => const [
                PopupMenuItem(value: (1280, 720), child: Text('1280 × 720')),
                PopupMenuItem(value: (1920, 1080), child: Text('1920 × 1080')),
                PopupMenuItem(value: (2560, 1440), child: Text('2560 × 1440')),
              ],
            ),
            IconButton(
              tooltip: _trackpadMode ? '切换到直触模式' : '切换到触控板模式',
              icon: Icon(_trackpadMode ? Icons.touch_app : Icons.mouse),
              onPressed: () => setState(() => _trackpadMode = !_trackpadMode),
            ),
          ],
        ),
        body: Column(
          children: [
            Expanded(
              child: LayoutBuilder(
                builder: (context, constraints) {
                  final viewport =
                      Size(constraints.maxWidth, constraints.maxHeight);
                  return Listener(
                    onPointerSignal: _handlePointerSignal,
                    child: GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onPanUpdate: (d) => _handlePanUpdate(d, viewport),
                      onTap: () => _handleTap(0),
                      onSecondaryTap: () => _handleTap(2),
                      child: Container(
                        color: Colors.black,
                        alignment: Alignment.center,
                        child: textureId != null
                            ? Texture(textureId: textureId)
                            : _frameImage != null
                                ? Stack(
                                    fit: StackFit.expand,
                                    children: [
                                      RawImage(
                                        image: _frameImage,
                                        fit: BoxFit.contain,
                                        filterQuality: FilterQuality.low,
                                      ),
                                      if (_disconnectReason != null)
                                        ColoredBox(
                                          color: Colors.black54,
                                          child: Center(
                                            child: Padding(
                                              padding: const EdgeInsets.all(24),
                                              child: Column(
                                                mainAxisSize: MainAxisSize.min,
                                                children: [
                                                  Text(
                                                    _status,
                                                    style: const TextStyle(
                                                      color: Colors.white,
                                                      fontSize: 16,
                                                    ),
                                                    textAlign: TextAlign.center,
                                                  ),
                                                  const SizedBox(height: 8),
                                                  SelectableText(
                                                    _disconnectReason!,
                                                    style: const TextStyle(
                                                      color: Colors.redAccent,
                                                    ),
                                                    textAlign: TextAlign.center,
                                                  ),
                                                ],
                                              ),
                                            ),
                                          ),
                                        ),
                                    ],
                                  )
                                : Padding(
                                    padding: const EdgeInsets.all(24),
                                    child: Column(
                                      mainAxisSize: MainAxisSize.min,
                                      children: [
                                        Text(
                                          _status,
                                          style: const TextStyle(
                                            color: Colors.white,
                                            fontSize: 16,
                                          ),
                                          textAlign: TextAlign.center,
                                        ),
                                        if (_disconnectReason != null) ...[
                                          const SizedBox(height: 8),
                                          SelectableText(
                                            _disconnectReason!,
                                            style: const TextStyle(
                                              color: Colors.redAccent,
                                            ),
                                            textAlign: TextAlign.center,
                                          ),
                                        ],
                                        const SizedBox(height: 12),
                                        Text(
                                          '外部纹理渲染槽位（session=#$_sessionId · ${snap?.width ?? 1920}x${snap?.height ?? 1080} · ${widget.device.h264Only ? "H.264 4:2:0" : "HEVC"} · ${_trackpadMode ? "触控板模式" : "直触模式"}）',
                                          style: const TextStyle(
                                              color: Colors.white70),
                                          textAlign: TextAlign.center,
                                        ),
                                      ],
                                    ),
                                  ),
                      ),
                    ),
                  );
                },
              ),
            ),
            SafeArea(
              top: false,
              child: SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
                child: Row(
                  children: [
                    _modifierChip('Esc', 0xFF1B),
                    _modifierChip('Ctrl', 0xFFE3, sticky: true),
                    _modifierChip('Alt', 0xFFE9, sticky: true),
                    _modifierChip('Meta', 0xFFEB, sticky: true),
                    _modifierChip('Shift', 0xFFE1, sticky: true),
                    _modifierChip('←', 0xFF51),
                    _modifierChip('↑', 0xFF52),
                    _modifierChip('↓', 0xFF54),
                    _modifierChip('→', 0xFF53),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _ConnectDialog extends StatefulWidget {
  const _ConnectDialog({required this.device});

  final RemoteDevice device;

  @override
  State<_ConnectDialog> createState() => _ConnectDialogState();
}

class _ConnectDialogState extends State<_ConnectDialog> {
  final TextEditingController _passwordCtrl = TextEditingController();
  final TextEditingController _pinCtrl = TextEditingController();

  @override
  void dispose() {
    _passwordCtrl.dispose();
    _pinCtrl.dispose();
    super.dispose();
  }

  void _submit() {
    Navigator.of(context).pop(
      _ConnectCredentials(
        password: _passwordCtrl.text,
        pin: _pinCtrl.text.trim(),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final device = widget.device;
    return AlertDialog(
      title: Text('连接 ${device.name}'),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              '${device.host}:${device.port} · ${device.protocol.displayName}',
            ),
            const SizedBox(height: 12),
            TextField(
              key: const Key('session-password'),
              controller: _passwordCtrl,
              obscureText: true,
              autofocus: true,
              decoration: const InputDecoration(
                labelText: '密码（仅驻留内存，不落盘）',
                hintText: '留空则读取环境变量',
              ),
              onSubmitted: (_) => _submit(),
            ),
            const SizedBox(height: 8),
            TextField(
              key: const Key('session-pin'),
              controller: _pinCtrl,
              decoration: const InputDecoration(
                labelText: 'TLS 证书 SHA-256 指纹（可选）',
                hintText: '64 位十六进制；留空则使用 TOFU 校验',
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
      title: const Text('发送文本到远端'),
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
