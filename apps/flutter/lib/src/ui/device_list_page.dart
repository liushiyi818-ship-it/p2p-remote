import 'package:flutter/material.dart';

import '../bridge/pr_ffi_api.dart';
import '../models/device.dart';
import 'session_page.dart';

/// 设备库主页（M2-6 骨架）。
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

  void _openSession(RemoteDevice device) {
    Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => SessionPage(device: device, bridge: widget.bridge),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('p2p-remote 设备库'),
      ),
      body: ListView.builder(
        itemCount: _devices.length,
        itemBuilder: (context, index) {
          final d = _devices[index];
          return ListTile(
            leading: Icon(
              d.protocol == ProtocolKind.rdp ? Icons.desktop_windows : Icons.laptop_mac,
            ),
            title: Text(d.name),
            subtitle: Text('${d.protocol.displayName} · ${d.host}:${d.port}'),
            trailing: Chip(
              label: Text(d.h264Only ? 'H.264' : 'HEVC'),
            ),
            onTap: () => _openSession(d),
          );
        },
      ),
    );
  }
}
