import 'package:flutter/material.dart';

import '../bridge/pr_ffi_api.dart';
import '../models/device.dart';
import 'session_page.dart';

enum _P2pMode { guest, host }

/// P2P 房间连接页：
/// - 控制端（访客）：加入房间并在本地监听端口，随后打开远程会话。
/// - 被控端（主机）：注册房间并把本机服务（如 Windows RDP 3389）暴露给访客。
class P2pPage extends StatefulWidget {
  const P2pPage({super.key, required this.bridge});

  final PrFfiBridge bridge;

  @override
  State<P2pPage> createState() => _P2pPageState();
}

class _P2pPageState extends State<P2pPage> {
  final _serverCtrl = TextEditingController(text: '127.0.0.1:7000');
  final _roomCtrl = TextEditingController();
  final _tokenCtrl = TextEditingController();
  final _listenCtrl = TextEditingController(text: '127.0.0.1:13389');
  final _targetCtrl = TextEditingController(text: '127.0.0.1:3389');

  _P2pMode _mode = _P2pMode.guest;
  ProtocolKind _protocol = ProtocolKind.rdp;
  bool _forceRelay = false;
  bool _busy = false;
  String? _error;
  P2pTunnelHandle? _tunnel;
  P2pTunnelState? _tunnelState;

  @override
  void dispose() {
    _tunnel?.stop();
    _serverCtrl.dispose();
    _roomCtrl.dispose();
    _tokenCtrl.dispose();
    _listenCtrl.dispose();
    _targetCtrl.dispose();
    super.dispose();
  }

  bool get _tunnelActive => _tunnelState?.active ?? false;

  Future<void> _startTunnel() async {
    if (_busy) return;
    final server = _serverCtrl.text.trim();
    final room = _roomCtrl.text.trim();
    final token = _tokenCtrl.text;
    if (server.isEmpty || room.isEmpty || token.isEmpty) {
      setState(() => _error = '请填写服务端地址、房间号与房间令牌');
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final P2pTunnelHandle handle;
      if (_mode == _P2pMode.guest) {
        final listen = _listenCtrl.text.trim();
        if (listen.isEmpty) {
          throw ArgumentError('请填写本地监听地址');
        }
        handle = await widget.bridge.startP2pGuest(
          P2pGuestConfig(
            server: server,
            room: room,
            token: token,
            listen: listen,
            forceRelay: _forceRelay,
          ),
        );
      } else {
        final target = _targetCtrl.text.trim();
        if (target.isEmpty) {
          throw ArgumentError('请填写本机目标服务地址');
        }
        handle = await widget.bridge.startP2pHost(
          P2pHostConfig(
            server: server,
            room: room,
            token: token,
            target: target,
            forceRelay: _forceRelay,
          ),
        );
      }
      final state = await handle.currentState();
      if (!mounted) {
        await handle.stop();
        return;
      }
      setState(() {
        _tunnel = handle;
        _tunnelState = state;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() => _error = e.toString());
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _stopTunnel() async {
    final tunnel = _tunnel;
    if (tunnel == null || _busy) return;
    setState(() => _busy = true);
    try {
      await tunnel.stop();
      final state = await tunnel.currentState();
      if (!mounted) return;
      setState(() => _tunnelState = state);
    } catch (e) {
      if (!mounted) return;
      setState(() => _error = e.toString());
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  int _localPort() {
    final addr = _tunnelState?.localListenAddr;
    if (addr == null) return ProtocolKind.rdp.defaultPort;
    final idx = addr.lastIndexOf(':');
    if (idx < 0) return ProtocolKind.rdp.defaultPort;
    return int.tryParse(addr.substring(idx + 1)) ?? ProtocolKind.rdp.defaultPort;
  }

  void _openSession() {
    final state = _tunnelState;
    if (state == null || !state.active) return;
    final device = RemoteDevice(
      id: 'p2p:${state.room}',
      name: 'P2P · ${state.room}',
      host: '127.0.0.1',
      port: _localPort(),
      protocol: _protocol,
      h264Only: true,
    );
    Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => SessionPage(device: device, bridge: widget.bridge),
      ),
    );
  }

  Widget _stateCard() {
    final state = _tunnelState;
    if (state == null) return const SizedBox.shrink();
    return Card(
      margin: const EdgeInsets.only(top: 12),
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Icon(
                  state.active ? Icons.link : Icons.link_off,
                  color: state.active ? Colors.green : Colors.grey,
                ),
                const SizedBox(width: 8),
                Text(state.active ? '隧道已建立' : '隧道已停止'),
              ],
            ),
            const SizedBox(height: 8),
            Text('路径：${state.path.displayName}'),
            if (state.peerAddr != null) Text('对端：${state.peerAddr}'),
            if (state.localListenAddr != null) Text('本地监听：${state.localListenAddr}'),
            if (state.targetAddr != null) Text('目标服务：${state.targetAddr}'),
            if (_mode == _P2pMode.guest && state.active) ...[
              const SizedBox(height: 8),
              Text('本地会话地址：127.0.0.1:${_localPort()}（${_protocol.displayName}）'),
            ],
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final isGuest = _mode == _P2pMode.guest;
    return Scaffold(
      appBar: AppBar(title: const Text('P2P 远程连接')),
      body: SingleChildScrollView(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SegmentedButton<_P2pMode>(
              segments: const [
                ButtonSegment(
                  value: _P2pMode.guest,
                  icon: Icon(Icons.devices),
                  label: Text('控制端'),
                ),
                ButtonSegment(
                  value: _P2pMode.host,
                  icon: Icon(Icons.computer),
                  label: Text('被控端'),
                ),
              ],
              selected: {_mode},
              onSelectionChanged: _tunnelActive
                  ? null
                  : (Set<_P2pMode> selection) {
                      if (selection.isEmpty) return;
                      setState(() {
                        _mode = selection.first;
                        _error = null;
                      });
                    },
            ),
            const SizedBox(height: 12),
            TextField(
              key: const Key('p2p-server'),
              controller: _serverCtrl,
              decoration: const InputDecoration(
                labelText: 'P2P 服务端地址',
                hintText: 'host:7000（TCP/UDP 同端口）',
                border: OutlineInputBorder(),
                isDense: true,
              ),
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('p2p-room'),
              controller: _roomCtrl,
              decoration: const InputDecoration(
                labelText: '房间号',
                border: OutlineInputBorder(),
                isDense: true,
              ),
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('p2p-token'),
              controller: _tokenCtrl,
              obscureText: true,
              decoration: const InputDecoration(
                labelText: '房间令牌（仅内存，不落盘）',
                border: OutlineInputBorder(),
                isDense: true,
              ),
            ),
            const SizedBox(height: 10),
            if (isGuest) ...[
              TextField(
                key: const Key('p2p-listen'),
                controller: _listenCtrl,
                decoration: const InputDecoration(
                  labelText: '本地监听地址',
                  hintText: '127.0.0.1:13389',
                  border: OutlineInputBorder(),
                  isDense: true,
                ),
              ),
              const SizedBox(height: 10),
              DropdownButtonFormField<ProtocolKind>(
                value: _protocol,
                decoration: const InputDecoration(
                  labelText: '远程协议（打开本地会话时使用）',
                  border: OutlineInputBorder(),
                  isDense: true,
                ),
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
                  setState(() => _protocol = v);
                },
              ),
            ] else ...[
              TextField(
                key: const Key('p2p-target'),
                controller: _targetCtrl,
                decoration: const InputDecoration(
                  labelText: '本机目标服务地址',
                  hintText: '127.0.0.1:3389（Windows RDP）',
                  border: OutlineInputBorder(),
                  isDense: true,
                ),
              ),
            ],
            const SizedBox(height: 4),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text('强制走服务端中继'),
              subtitle: const Text('跳过 UDP 打洞；防火墙限制 UDP 时使用'),
              value: _forceRelay,
              onChanged: _tunnelActive
                  ? null
                  : (v) => setState(() => _forceRelay = v),
            ),
            if (_error != null) ...[
              const SizedBox(height: 4),
              Text(
                _error!,
                style: TextStyle(color: Theme.of(context).colorScheme.error),
              ),
            ],
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                FilledButton.icon(
                  key: const Key('p2p-start'),
                  onPressed: _busy || _tunnelActive ? null : _startTunnel,
                  icon: _busy
                      ? const SizedBox(
                          width: 16,
                          height: 16,
                          child: CircularProgressIndicator(strokeWidth: 2),
                        )
                      : const Icon(Icons.play_arrow),
                  label: Text(isGuest ? '加入房间' : '开始共享'),
                ),
                OutlinedButton.icon(
                  key: const Key('p2p-stop'),
                  onPressed: _busy || !_tunnelActive ? null : _stopTunnel,
                  icon: const Icon(Icons.stop),
                  label: const Text('停止隧道'),
                ),
                if (isGuest)
                  FilledButton.tonalIcon(
                    key: const Key('p2p-open-session'),
                    onPressed:
                        _tunnelActive ? _openSession : null,
                    icon: const Icon(Icons.desktop_windows),
                    label: const Text('打开远程会话'),
                  ),
              ],
            ),
            _stateCard(),
            const SizedBox(height: 12),
            const Text(
              '说明：两端先尝试 UDP 打洞直连；失败后自动经服务端 TCP 中继。房间令牌仅由调用方传入，不写入本地存储。',
              style: TextStyle(fontSize: 12, color: Colors.grey),
            ),
          ],
        ),
      ),
    );
  }
}
