import 'package:flutter/material.dart';

import '../bridge/pr_ffi_api.dart';
import '../models/device.dart';
import 'app_theme.dart';
import 'p2p_page.dart';
import 'session_page.dart';
import 'settings_page.dart';
import 'ssh_terminal_page.dart';

/// 设备库主页：支持搜索、协议筛选、局域网 mDNS 扫描、手动添加/删除设备。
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

  final TextEditingController _searchCtrl = TextEditingController();
  ProtocolKind? _filter;
  String _query = '';
  bool _scanning = false;
  ClientSettings _settings = const ClientSettings();

  @override
  void initState() {
    super.initState();
    _restoreDevices();
  }

  @override
  void dispose() {
    _searchCtrl.dispose();
    super.dispose();
  }

  List<RemoteDevice> get _visibleDevices {
    return _devices.where((d) {
      if (_filter != null && d.protocol != _filter) return false;
      if (_query.isEmpty) return true;
      final haystack =
          '${d.name} ${d.host} ${d.username ?? ''} ${d.protocol.displayName}'
              .toLowerCase();
      return haystack.contains(_query);
    }).toList();
  }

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
          title: Row(
            children: [
              Container(
                width: 36,
                height: 36,
                decoration: BoxDecoration(
                  color: AppColors.primary.withValues(alpha: 0.16),
                  borderRadius: BorderRadius.circular(10),
                ),
                child: const Icon(
                  Icons.add_to_queue_rounded,
                  color: AppColors.primary,
                  size: 20,
                ),
              ),
              const SizedBox(width: 10),
              const Expanded(child: Text('添加远程设备')),
            ],
          ),
          content: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                TextField(
                  controller: nameCtrl,
                  decoration: const InputDecoration(
                    labelText: '显示名称',
                    hintText: '例如：办公室 Windows',
                  ),
                ),
                const SizedBox(height: 12),
                TextField(
                  controller: hostCtrl,
                  autocorrect: false,
                  decoration: const InputDecoration(
                    labelText: '主机 / IP',
                    hintText: '例如：192.168.1.20',
                  ),
                ),
                const SizedBox(height: 12),
                DropdownButtonFormField<ProtocolKind>(
                  initialValue: protocol,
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
                const SizedBox(height: 12),
                TextField(
                  controller: portCtrl,
                  keyboardType: TextInputType.number,
                  decoration: const InputDecoration(labelText: '端口'),
                ),
                const SizedBox(height: 12),
                TextField(
                  controller: userCtrl,
                  autocorrect: false,
                  decoration: const InputDecoration(labelText: '用户名（可选）'),
                ),
                const SizedBox(height: 6),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: const Text(
                    '强制 H.264 4:2:0',
                    style: TextStyle(fontSize: 14),
                  ),
                  subtitle: const Text(
                    '推荐 Android / AMD 设备开启',
                    style: TextStyle(fontSize: 12),
                  ),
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
            : SessionPage(
                device: device,
                bridge: widget.bridge,
                onDeviceUpdated: _updateDevice,
              ),
      ),
    );
  }

  Future<void> _updateDevice(RemoteDevice updated) async {
    final index = _devices.indexWhere((d) => d.id == updated.id);
    if (index < 0) return;
    setState(() => _devices[index] = updated);
    await _persistDevices();
  }

  IconData _iconFor(ProtocolKind kind) => switch (kind) {
        ProtocolKind.appleScreenSharing => Icons.laptop_mac,
        ProtocolKind.rdp => Icons.desktop_windows,
        ProtocolKind.vnc => Icons.monitor,
        ProtocolKind.ssh => Icons.terminal,
      };

  Color _colorFor(ProtocolKind kind) => switch (kind) {
        ProtocolKind.appleScreenSharing => const Color(0xFF9B8CFF),
        ProtocolKind.rdp => AppColors.primary,
        ProtocolKind.vnc => AppColors.accent,
        ProtocolKind.ssh => AppColors.warning,
      };

  Widget _headerAction({
    required IconData icon,
    required String tooltip,
    required VoidCallback? onPressed,
    bool busy = false,
  }) {
    return Padding(
      padding: const EdgeInsets.only(left: 8),
      child: Material(
        color: AppColors.surface,
        shape: const CircleBorder(side: BorderSide(color: AppColors.border)),
        clipBehavior: Clip.antiAlias,
        child: IconButton(
          tooltip: tooltip,
          onPressed: onPressed,
          icon: busy
              ? const SizedBox(
                  width: 18,
                  height: 18,
                  child: CircularProgressIndicator(strokeWidth: 2),
                )
              : Icon(icon, size: 20, color: AppColors.textPrimary),
        ),
      ),
    );
  }

  Widget _buildHeader(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 14, 16, 4),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Text(
                  '我的设备',
                  style: TextStyle(
                    color: AppColors.textPrimary,
                    fontSize: 26,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 0.4,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  'p2p-remote · ${_devices.length} 台设备',
                  style: const TextStyle(
                    color: AppColors.textSecondary,
                    fontSize: 12,
                  ),
                ),
              ],
            ),
          ),
          _headerAction(
            icon: Icons.hub_outlined,
            tooltip: 'P2P 远程连接',
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => P2pPage(bridge: widget.bridge),
                ),
              );
            },
          ),
          _headerAction(
            icon: Icons.settings_outlined,
            tooltip: '客户端设置',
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
          _headerAction(
            icon: Icons.radar_rounded,
            tooltip: '扫描局域网设备',
            busy: _scanning,
            onPressed: _scanning ? null : _scanLan,
          ),
        ],
      ),
    );
  }

  Widget _buildSearchAndFilters() {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(20, 16, 20, 10),
          child: TextField(
            controller: _searchCtrl,
            onChanged: (value) =>
                setState(() => _query = value.trim().toLowerCase()),
            textInputAction: TextInputAction.search,
            decoration: InputDecoration(
              hintText: '搜索名称、IP 或用户名',
              isDense: true,
              prefixIcon: const Icon(
                Icons.search_rounded,
                color: AppColors.textTertiary,
                size: 20,
              ),
              suffixIcon: _query.isEmpty
                  ? null
                  : IconButton(
                      tooltip: '清除搜索',
                      icon: const Icon(
                        Icons.close_rounded,
                        size: 18,
                        color: AppColors.textTertiary,
                      ),
                      onPressed: () {
                        _searchCtrl.clear();
                        setState(() => _query = '');
                      },
                    ),
            ),
          ),
        ),
        SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          padding: const EdgeInsets.fromLTRB(20, 0, 20, 8),
          child: Row(
            children: [
              FilterChip(
                label: const Text('全部'),
                selected: _filter == null,
                showCheckmark: false,
                onSelected: (_) => setState(() => _filter = null),
              ),
              const SizedBox(width: 8),
              ...ProtocolKind.values.map(
                (p) => Padding(
                  padding: const EdgeInsets.only(right: 8),
                  child: FilterChip(
                    label: Text(p.displayName),
                    selected: _filter == p,
                    showCheckmark: false,
                    onSelected: (_) => setState(() => _filter = p),
                  ),
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _tag(String text, Color color) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.12),
        borderRadius: BorderRadius.circular(8),
        border: Border.all(color: color.withValues(alpha: 0.28)),
      ),
      child: Text(
        text,
        style: TextStyle(
          color: color,
          fontSize: 10.5,
          fontWeight: FontWeight.w600,
          height: 1.2,
        ),
      ),
    );
  }

  Widget _buildDeviceCard(RemoteDevice d) {
    final accent = _colorFor(d.protocol);
    final username = d.username?.trim() ?? '';
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 0, 20, 12),
      child: Material(
        color: AppColors.surface,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(18),
          side: const BorderSide(color: AppColors.border),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: () => _openSession(d),
          child: Padding(
            padding: const EdgeInsets.fromLTRB(14, 14, 6, 14),
            child: Row(
              children: [
                Container(
                  width: 48,
                  height: 48,
                  decoration: BoxDecoration(
                    color: accent.withValues(alpha: 0.16),
                    borderRadius: BorderRadius.circular(14),
                  ),
                  child: Icon(_iconFor(d.protocol), color: accent, size: 26),
                ),
                const SizedBox(width: 14),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        d.name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: AppColors.textPrimary,
                          fontSize: 15,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      const SizedBox(height: 4),
                      Row(
                        children: [
                          const Icon(
                            Icons.lan_outlined,
                            size: 13,
                            color: AppColors.textTertiary,
                          ),
                          const SizedBox(width: 4),
                          Expanded(
                            child: Text(
                              '${d.host}:${d.port}',
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                color: AppColors.textSecondary,
                                fontSize: 12,
                              ),
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: 8),
                      Wrap(
                        spacing: 6,
                        runSpacing: 4,
                        children: [
                          _tag(d.protocol.displayName, accent),
                          if (username.isNotEmpty)
                            _tag(username, AppColors.accent),
                          _tag(d.h264Only ? 'H.264' : 'HEVC',
                              AppColors.textSecondary),
                        ],
                      ),
                    ],
                  ),
                ),
                IconButton(
                  tooltip: '删除设备',
                  icon: const Icon(Icons.delete_outline),
                  color: AppColors.textTertiary,
                  onPressed: () => _removeDevice(d),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _buildEmptyState() {
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(32),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Container(
              width: 72,
              height: 72,
              decoration: BoxDecoration(
                color: AppColors.surface,
                shape: BoxShape.circle,
                border: Border.all(color: AppColors.border),
              ),
              child: const Icon(
                Icons.devices_other_rounded,
                size: 34,
                color: AppColors.textTertiary,
              ),
            ),
            const SizedBox(height: 16),
            const Text(
              '暂无匹配设备',
              style: TextStyle(
                color: AppColors.textPrimary,
                fontSize: 15,
                fontWeight: FontWeight.w600,
              ),
            ),
            const SizedBox(height: 6),
            const Text(
              '点击右上角扫描局域网，或右下角手动添加设备',
              textAlign: TextAlign.center,
              style: TextStyle(color: AppColors.textSecondary, fontSize: 12),
            ),
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final visible = _visibleDevices;
    return Scaffold(
      body: SafeArea(
        child: Column(
          children: [
            _buildHeader(context),
            _buildSearchAndFilters(),
            Expanded(
              child: visible.isEmpty
                  ? _buildEmptyState()
                  : ListView.builder(
                      padding: const EdgeInsets.only(top: 4, bottom: 96),
                      itemCount: visible.length,
                      itemBuilder: (context, index) =>
                          _buildDeviceCard(visible[index]),
                    ),
            ),
          ],
        ),
      ),
      floatingActionButton: FloatingActionButton.extended(
        onPressed: _showAddDialog,
        backgroundColor: AppColors.primary,
        foregroundColor: Colors.white,
        elevation: 2,
        icon: const Icon(Icons.add_rounded),
        label: const Text(
          '添加设备',
          style: TextStyle(fontWeight: FontWeight.w600),
        ),
      ),
    );
  }
}
