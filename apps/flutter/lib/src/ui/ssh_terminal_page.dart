import 'package:flutter/material.dart';

import '../models/device.dart';

/// SSH 终端与 SFTP 文件浏览占位页（M2-3）。
/// 后续在接入 `xterm` 与 `flutter_rust_bridge` 后对接 `crates/pr-ssh` 的 PTY 与 SFTP 流。
class SshTerminalPage extends StatefulWidget {
  const SshTerminalPage({super.key, required this.device});

  final RemoteDevice device;

  @override
  State<SshTerminalPage> createState() => _SshTerminalPageState();
}

class _SshTerminalPageState extends State<SshTerminalPage> {
  final TextEditingController _cmdCtrl = TextEditingController();
  final List<String> _lines = [];
  bool _showSftp = false;

  @override
  void initState() {
    super.initState();
    final user = widget.device.username ?? 'user';
    _lines.add(
      '准备连接 ssh $user@${widget.device.host}:${widget.device.port} (xterm-256color)...',
    );
    _lines.add('提示：接入 flutter_rust_bridge 后将由 russh 0.66 驱动实时交互式 PTY。');
  }

  @override
  void dispose() {
    _cmdCtrl.dispose();
    super.dispose();
  }

  void _submitCommand() {
    final cmd = _cmdCtrl.text.trim();
    if (cmd.isEmpty) return;
    setState(() {
      _lines.add('\$ $cmd');
      _lines.add('[离线预览] 命令已排队，等待 russh 会话连接。');
    });
    _cmdCtrl.clear();
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: Text('${widget.device.name} · SSH'),
        actions: [
          IconButton(
            tooltip: _showSftp ? '切换到终端' : '切换到 SFTP 视图',
            icon: Icon(_showSftp ? Icons.terminal : Icons.folder_open),
            onPressed: () => setState(() => _showSftp = !_showSftp),
          ),
        ],
      ),
      body: _showSftp
          ? const Center(
              child: Text('SFTP 文件浏览器占位（对接 pr_ssh::SftpEntry 列表与上传/下载）'),
            )
          : Column(
              children: [
                Expanded(
                  child: Container(
                    width: double.infinity,
                    color: const Color(0xFF111318),
                    padding: const EdgeInsets.all(12),
                    child: ListView.builder(
                      itemCount: _lines.length,
                      itemBuilder: (_, idx) => Text(
                        _lines[idx],
                        style: const TextStyle(
                          color: Colors.greenAccent,
                          fontFamily: 'monospace',
                          fontSize: 13,
                        ),
                      ),
                    ),
                  ),
                ),
                SafeArea(
                  top: false,
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                    child: Row(
                      children: [
                        Expanded(
                          child: TextField(
                            controller: _cmdCtrl,
                            decoration: const InputDecoration(
                              hintText: '输入命令（离线预览）',
                              border: OutlineInputBorder(),
                              isDense: true,
                            ),
                            onSubmitted: (_) => _submitCommand(),
                          ),
                        ),
                        const SizedBox(width: 8),
                        FilledButton(
                          onPressed: _submitCommand,
                          child: const Text('发送'),
                        ),
                      ],
                    ),
                  ),
                ),
              ],
            ),
    );
  }
}
