import 'package:flutter/material.dart';

/// Windows / Android 客户端设置模型（不含任何明文凭据）。
class ClientSettings {
  const ClientSettings({
    this.defaultH264Only = true,
    this.defaultWidth = 1920,
    this.defaultHeight = 1080,
    this.defaultRefreshHz = 60,
    this.trackpadSensitivity = 1.5,
    this.lanScanTimeoutMs = 1500,
  });

  /// 默认强制 H.264 4:2:0（payload 123），避免 Android / AMD 显卡 4:4:4 硬解兼容问题。
  final bool defaultH264Only;
  final int defaultWidth;
  final int defaultHeight;
  final int defaultRefreshHz;
  final double trackpadSensitivity;
  final int lanScanTimeoutMs;

  ClientSettings copyWith({
    bool? defaultH264Only,
    int? defaultWidth,
    int? defaultHeight,
    int? defaultRefreshHz,
    double? trackpadSensitivity,
    int? lanScanTimeoutMs,
  }) =>
      ClientSettings(
        defaultH264Only: defaultH264Only ?? this.defaultH264Only,
        defaultWidth: defaultWidth ?? this.defaultWidth,
        defaultHeight: defaultHeight ?? this.defaultHeight,
        defaultRefreshHz: defaultRefreshHz ?? this.defaultRefreshHz,
        trackpadSensitivity: trackpadSensitivity ?? this.trackpadSensitivity,
        lanScanTimeoutMs: lanScanTimeoutMs ?? this.lanScanTimeoutMs,
      );
}

/// 客户端通用设置页。
class SettingsPage extends StatefulWidget {
  const SettingsPage({
    super.key,
    required this.initialSettings,
    required this.onChanged,
  });

  final ClientSettings initialSettings;
  final ValueChanged<ClientSettings> onChanged;

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  late ClientSettings _settings;

  @override
  void initState() {
    super.initState();
    _settings = widget.initialSettings;
  }

  void _update(ClientSettings next) {
    setState(() => _settings = next);
    widget.onChanged(next);
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('客户端设置')),
      body: ListView(
        children: [
          SwitchListTile(
            title: const Text('默认强制 H.264 4:2:0'),
            subtitle: const Text('推荐在 Android MediaCodec 与 Windows AMD 显卡上保持开启'),
            value: _settings.defaultH264Only,
            onChanged: (v) => _update(_settings.copyWith(defaultH264Only: v)),
          ),
          const Divider(height: 1),
          ListTile(
            title: const Text('默认分辨率'),
            subtitle: Text('${_settings.defaultWidth} × ${_settings.defaultHeight} @ ${_settings.defaultRefreshHz}Hz'),
            trailing: DropdownButton<(int, int)>(
              value: (_settings.defaultWidth, _settings.defaultHeight),
              items: const [
                DropdownMenuItem(value: (1280, 720), child: Text('1280 × 720')),
                DropdownMenuItem(value: (1920, 1080), child: Text('1920 × 1080')),
                DropdownMenuItem(value: (2560, 1440), child: Text('2560 × 1440')),
              ],
              onChanged: (res) {
                if (res == null) return;
                _update(_settings.copyWith(defaultWidth: res.$1, defaultHeight: res.$2));
              },
            ),
          ),
          const Divider(height: 1),
          ListTile(
            title: const Text('触控板指针灵敏度'),
            subtitle: Slider(
              min: 0.5,
              max: 3.0,
              divisions: 10,
              label: _settings.trackpadSensitivity.toStringAsFixed(1),
              value: _settings.trackpadSensitivity,
              onChanged: (v) => _update(_settings.copyWith(trackpadSensitivity: v)),
            ),
          ),
          const Divider(height: 1),
          ListTile(
            title: const Text('局域网 mDNS 扫描超时'),
            subtitle: Text('${_settings.lanScanTimeoutMs} ms'),
            trailing: DropdownButton<int>(
              value: _settings.lanScanTimeoutMs,
              items: const [
                DropdownMenuItem(value: 1000, child: Text('1 秒')),
                DropdownMenuItem(value: 1500, child: Text('1.5 秒')),
                DropdownMenuItem(value: 3000, child: Text('3 秒')),
                DropdownMenuItem(value: 5000, child: Text('5 秒')),
              ],
              onChanged: (ms) {
                if (ms == null) return;
                _update(_settings.copyWith(lanScanTimeoutMs: ms));
              },
            ),
          ),
          const Divider(height: 1),
          const ListTile(
            leading: Icon(Icons.security),
            title: Text('凭据与主机指纹安全'),
            subtitle: Text('密码/私钥仅存系统钥匙串，主机公钥采用 TOFU（known_hosts.json）固定'),
          ),
        ],
      ),
    );
  }
}
