import 'package:flutter/material.dart';

import '../bridge/pr_ffi_api.dart';
import '../models/device.dart';

/// 远程会话页：
/// - 支持 `Texture(textureId: ...)` 零拷贝外部纹理渲染（Windows D3D11 / Android SurfaceTexture）
/// - 触控板模式 / 直触模式切换与手势坐标转发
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

class _SessionPageState extends State<SessionPage> {
  int? _sessionId;
  SessionSnapshot? _snapshot;
  bool _trackpadMode = true;
  Offset _cursor = const Offset(960, 540);
  final Set<int> _heldModifiers = {};

  @override
  void initState() {
    super.initState();
    _initSession();
  }

  Future<void> _initSession() async {
    final id = await widget.bridge.createSession(widget.device);
    if (!mounted) return;
    final list = await widget.bridge.listSnapshots();
    final snap = list.where((s) => s.sessionId == id).firstOrNull;
    if (!mounted) return;
    setState(() {
      _sessionId = id;
      _snapshot = snap;
    });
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

    if (_trackpadMode) {
      final nx = (_cursor.dx + details.delta.dx * 1.5).clamp(0.0, snap.width - 1.0);
      final ny = (_cursor.dy + details.delta.dy * 1.5).clamp(0.0, snap.height - 1.0);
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
    final x = _cursor.dx.round();
    final y = _cursor.dy.round();
    widget.bridge.sendPointerButton(id, button, true, x, y);
    widget.bridge.sendPointerButton(id, button, false, x, y);
  }

  @override
  void dispose() {
    _releaseAllModifiers();
    final id = _sessionId;
    if (id != null) {
      widget.bridge.detachExternalTexture(id);
      widget.bridge.closeSession(id);
    }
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
    return Scaffold(
      appBar: AppBar(
        title: Text('${widget.device.name} (${widget.device.host})'),
        actions: [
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
                final viewport = Size(constraints.maxWidth, constraints.maxHeight);
                return GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onPanUpdate: (d) => _handlePanUpdate(d, viewport),
                  onTap: () => _handleTap(0),
                  onSecondaryTap: () => _handleTap(2),
                  child: Container(
                    color: Colors.black,
                    alignment: Alignment.center,
                    child: textureId != null
                        ? Texture(textureId: textureId)
                        : Text(
                            _sessionId == null
                                ? '正在初始化会话...'
                                : '外部纹理渲染槽位（session=#$_sessionId · ${snap?.width ?? 1920}x${snap?.height ?? 1080} · ${widget.device.h264Only ? "H.264 4:2:0" : "HEVC"} · ${_trackpadMode ? "触控板模式" : "直触模式"}）',
                            style: const TextStyle(color: Colors.white70),
                            textAlign: TextAlign.center,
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
    );
  }
}
