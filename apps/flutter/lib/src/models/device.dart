/// 与 Rust 内核 `pr_core::ProtocolKind` 一一对应。
enum ProtocolKind {
  appleScreenSharing,
  rdp,
  vnc,
  ssh,
}

extension ProtocolKindLabel on ProtocolKind {
  String get displayName => switch (this) {
        ProtocolKind.appleScreenSharing => 'Apple 屏幕共享',
        ProtocolKind.rdp => 'Windows RDP',
        ProtocolKind.vnc => 'VNC',
        ProtocolKind.ssh => 'SSH 终端',
      };

  int get defaultPort => switch (this) {
        ProtocolKind.appleScreenSharing => 5900,
        ProtocolKind.rdp => 3389,
        ProtocolKind.vnc => 5900,
        ProtocolKind.ssh => 22,
      };
}

/// 设备库条目模型（凭据存系统钥匙串，不在此对象明文落盘）。
class RemoteDevice {
  const RemoteDevice({
    required this.id,
    required this.name,
    required this.host,
    required this.port,
    required this.protocol,
    this.username,
    this.group = '默认分组',
    this.h264Only = true,
  });

  final String id;
  final String name;
  final String host;
  final int port;
  final ProtocolKind protocol;
  final String? username;
  final String group;

  /// Android / AMD 显卡默认强制 H.264 4:2:0，避免 4:4:4 硬解兼容问题。
  final bool h264Only;
}
