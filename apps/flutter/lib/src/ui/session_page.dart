import 'package:flutter/material.dart';

import '../bridge/pr_ffi_api.dart';
import '../models/device.dart';

/// 远程会话页（M2-6 / M2-7 骨架）：
/// - 预留 `Texture(textureId: ...)` 零拷贝外部纹理渲染区（Windows D3D11 / Android SurfaceTexture）
/// - 触控板模式 / 直触模式切换
/// - 移动端常用修饰键与方向键工具栏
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
  bool _trackpadMode = true;

  @override
  void initState() {
    super.initState();
    _initSession();
  }

  Future<void> _initSession() async {
    final id = await widget.bridge.createSession(widget.device);
    if (!mounted) return;
    setState(() => _sessionId = id);
  }

  @override
  void dispose() {
    final id = _sessionId;
    if (id != null) {
      widget.bridge.closeSession(id);
    }
    super.dispose();
  }

  Widget _modifierButton(String label, int keysym) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 4),
      child: ActionChip(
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
    return Scaffold(
      appBar: AppBar(
        title: Text('${widget.device.name} (${widget.device.host})'),
        actions: [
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
            child: Container(
              color: Colors.black,
              alignment: Alignment.center,
              child: Text(
                _sessionId == null
                    ? '正在初始化会话...'
                    : '外部纹理渲染槽位（session=#$_sessionId · ${widget.device.h264Only ? "H.264 4:2:0" : "HEVC"} · ${_trackpadMode ? "触控板模式" : "直触模式"}）',
                style: const TextStyle(color: Colors.white70),
                textAlign: TextAlign.center,
              ),
            ),
          ),
          SafeArea(
            top: false,
            child: SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
              child: Row(
                children: [
                  _modifierButton('Esc', 0xFF1B),
                  _modifierButton('Ctrl', 0xFFE3),
                  _modifierButton('Alt', 0xFFE9),
                  _modifierButton('Meta', 0xFFEB),
                  _modifierButton('←', 0xFF51),
                  _modifierButton('↑', 0xFF52),
                  _modifierButton('↓', 0xFF54),
                  _modifierButton('→', 0xFF53),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}
