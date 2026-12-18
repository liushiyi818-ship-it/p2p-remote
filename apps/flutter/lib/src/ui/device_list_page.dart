import 'package:flutter/material.dart';

import '../bridge/pr_ffi_api.dart';
import '../models/device.dart';
import 'p2p_page.dart';
import 'session_page.dart';
import 'settings_page.dart';
import 'ssh_terminal_page.dart';

/// 设备库主页：支持协议筛选、局域网 mDNS 扫描、手动添加/删除设备。
class DeviceListPage extends StatefulWidget {
  const DeviceListPage({super.key, required this.bridge});

  final PrFfiBridge bridge;

  @override
  State<DeviceListPage> createState() => _DeviceListPageState();
}

class _DeviceListPageState extends State<DeviceListPage> {
  final List<RemoteDevice> _devices = [
    const RemoteDevice(
      id: 'demo-mac',
      name: 'Mac mini（局域网测试机）',
      host: 'mac.local',
      port: 5900,
      protocol: ProtocolKind.appleScreenSharing,
      username: 'user',
      h264Only: true,
    ),
    const RemoteDevice(
      id: 'demo-win',
      name: 'Windows 11 工作站',
      host: '192.168.1.20',
      port: 3389,
      protocol: ProtocolKind.rdp,
      h264Only: true,
    ),
  ];

  ProtocolKind? _filter;
  bool _scanning = false;
  ClientSettings _settings = const ClientSettings();

  @override
  void initState() {
    super.initState();
    _restoreDevices();
  }

  List<RemoteDevice> get _visibleDevices => _filter == null
      ? _devices
      : _devices.where((d) => d.protocol == _filter).toList();

  Future<void> _restoreDevices() async {
    try {
      final saved = await widget.bridge.loadDevices();
      if (!mounted || saved == null) return;
      setState(() {
        _devices
          ..clear()
          ..addAll(saved);
      });
    } catch (e) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('读取设备库失败：$e')),
      );
    }
  }

  Future<void> _persistDevices() async {
    try {
      await widget.bridge.saveDevices(List<RemoteDevice>.of(_devices));
    } catch (e) {
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('保存设备库失败：$e')),
      );
    }
  }

  Future<void> _removeDevice(RemoteDevice device) async {
    setState(() => _devices.remove(device));
    await _persistDevices();
  }

  Future<void> _scanLan() async {
    if (_scanning) return;
    setState(() => _scanning = true);
    try {
      final found = await widget.bridge
          .discoverLanDevices(timeoutMs: _settings.lanScanTimeoutMs);
      if (!mounted) return;
      var added = 0;
      setState(() {
        for (final item in found) {
          final exists = _devices.any(
            (d) => d.host == item.hostname && d.port == item.port,
          );
          if (!exists) {
            _devices.add(item.toRemoteDevice());
            added++;
          }
        }
      });
      if (added > 0) {
        await _persistDevices();
      }
      if (!mounted) return;
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text('扫描完成，发现 ${found.length} 台设备（新增 $added 台）')),
      );
    } finally {
      if (mounted) setState(() => _scanning = false);
    }
  }

  Future<void> _showAddDialog() async {
    final nameCtrl = TextEditingController();
    final hostCtrl = TextEditingController();
    final portCtrl = TextEditingController(text: '5900');
    final userCtrl = TextEditingController();
    var protocol = ProtocolKind.appleScreenSharing;
    var h264Only = _settings.defaultH264Only;

    final created = await showDialog<RemoteDevice>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setDialogState) => AlertDialog(
          title: const Text('添加远程设备'),
          content: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                TextField(
                  controller: nameCtrl,
                  decoration: const InputDecoration(labelText: '显示名称'),
                ),
                TextField(
                  controller: hostCtrl,
                  decoration: const InputDecoration(labelText: '主机 / IP'),
                ),
                const SizedBox(height: 8),
                DropdownButtonFormField<ProtocolKind>(
                  value: protocol,
                  decoration: const InputDecoration(labelText: '协议'),
                  items: ProtocolKind.values
                      .map(
                        (p) => DropdownMenuItem(
                          value: p,
                          child: Text(p.displayName),
                        ),
                      )
                      .toList(),
                  onChanged: (v) {
                    if (v == null) return;
                    setDialogState(() {
                      protocol = v;
                      portCtrl.text = v.defaultPort.toString();
                    });
                  },
                ),
                TextField(
                  controller: portCtrl,
                  keyboardType: TextInputType.number,
                  decoration: const InputDecoration(labelText: '端口'),
                ),
                TextField(
                  controller: userCtrl,
                  decoration: const InputDecoration(labelText: '用户名（可选）'),
                ),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: const Text('强制 H.264 4:2:0'),
                  subtitle: const Text('推荐 Android / AMD 设备开启'),
                  value: h264Only,
                  onChanged: (v) => setDialogState(() => h264Only = v),
                ),
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(ctx).pop(),
              child: const Text('取消'),
            ),
            FilledButton(
              onPressed: () {
                final host = hostCtrl.text.trim();
                if (host.isEmpty) return;
                final port =
                    int.tryParse(portCtrl.text.trim()) ?? protocol.defaultPort;
                final name =
                    nameCtrl.text.trim().isEmpty ? host : nameCtrl.text.trim();
                Navigator.of(ctx).pop(
                  RemoteDevice(
                    id: 'manual:${DateTime.now().microsecondsSinceEpoch}',
                    name: name,
                    host: host,
                    port: port,
                    protocol: protocol,
                    username: userCtrl.text.trim().isEmpty
                        ? null
                        : userCtrl.text.trim(),
                    h264Only: h264Only,
                  ),
                );
              },
              child: const Text('保存'),
            ),
          ],
        ),
      ),
    );

    if (created != null && mounted) {
      setState(() => _devices.add(created));
      await _persistDevices();
    }
  }

  void _openSession(RemoteDevice device) {
    Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => device.protocol == ProtocolKind.ssh
            ? SshTerminalPage(device: device)
            : SessionPage(device: device, bridge: widget.bridge),
      ),
    );
  }

  IconData _iconFor(ProtocolKind kind) => switch (kind) {
        ProtocolKind.appleScreenSharing => Icons.laptop_mac,
        ProtocolKind.rdp => Icons.desktop_windows,
        ProtocolKind.vnc => Icons.monitor,
        ProtocolKind.ssh => Icons.terminal,
      };

  @override
  Widget build(BuildContext context) {
    final visible = _visibleDevices;
    return Scaffold(
      appBar: AppBar(
        title: const Text('p2p-remote 设备库'),
        actions: [
          IconButton(
            tooltip: 'P2P 远程连接',
            icon: const Icon(Icons.hub_outlined),
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => P2pPage(bridge: widget.bridge),
                ),
              );
            },
          ),
          IconButton(
            tooltip: '客户端设置',
            icon: const Icon(Icons.settings_outlined),
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => SettingsPage(
                    initialSettings: _settings,
                    onChanged: (next) => setState(() => _settings = next),
                  ),
                ),
              );
            },
          ),
          IconButton(
            tooltip: '扫描局域网设备',
            onPressed: _scanning ? null : _scanLan,
            icon: _scanning
                ? const SizedBox(
                    width: 18,
                    height: 18,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  )
                : const Icon(Icons.radar),
          ),
        ],
      ),
      floatingActionButton: FloatingActionButton.extended(
        onPressed: _showAddDialog,
        icon: const Icon(Icons.add),
        label: const Text('添加设备'),
      ),
      body: Column(
        children: [
          SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
            child: Row(
              children: [
                FilterChip(
                  label: const Text('全部'),
                  selected: _filter == null,
                  onSelected: (_) => setState(() => _filter = null),
                ),
                const SizedBox(width: 8),
                ...ProtocolKind.values.map(
                  (p) => Padding(
                    padding: const EdgeInsets.only(right: 8),
                    child: FilterChip(
                      label: Text(p.displayName),
                      selected: _filter == p,
                      onSelected: (_) => setState(() => _filter = p),
                    ),
                  ),
                ),
              ],
            ),
          ),
          Expanded(
            child: visible.isEmpty
                ? const Center(child: Text('暂无匹配设备，点击右上角扫描或右下角添加'))
                : ListView.builder(
                    itemCount: visible.length,
                    itemBuilder: (context, index) {
                      final d = visible[index];
                      return ListTile(
                        leading: Icon(_iconFor(d.protocol)),
                        title: Text(d.name),
                        subtitle: Text(
                            '${d.protocol.displayName} · ${d.host}:${d.port}'),
                        trailing: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Chip(label: Text(d.h264Only ? 'H.264' : 'HEVC')),
                            IconButton(
                              tooltip: '删除设备',
                              icon: const Icon(Icons.delete_outline),
                              onPressed: () => _removeDevice(d),
                            ),
                          ],
                        ),
                        onTap: () => _openSession(d),
                      );
                    },
                  ),
          ),
        ],
      ),
    );
  }
}
