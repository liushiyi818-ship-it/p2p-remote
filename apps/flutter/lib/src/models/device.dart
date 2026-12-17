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

  String get rustName => switch (this) {
        ProtocolKind.appleScreenSharing => 'AppleScreenSharing',
        ProtocolKind.rdp => 'Rdp',
        ProtocolKind.vnc => 'Vnc',
        ProtocolKind.ssh => 'Ssh',
      };

  static ProtocolKind fromRustName(String value) => switch (value) {
        'AppleScreenSharing' => ProtocolKind.appleScreenSharing,
        'Rdp' => ProtocolKind.rdp,
        'Vnc' => ProtocolKind.vnc,
        'Ssh' => ProtocolKind.ssh,
        _ => ProtocolKind.appleScreenSharing,
      };
}

/// 与 Rust `pr_ffi::FfiDeviceInfo` 对应的局域网 mDNS 发现设备。
class DiscoveredDevice {
  const DiscoveredDevice({
    required this.instanceName,
    required this.hostname,
    required this.port,
    required this.protocol,
  });

  final String instanceName;
  final String hostname;
  final int port;
  final ProtocolKind protocol;

  factory DiscoveredDevice.fromJson(Map<String, dynamic> json) => DiscoveredDevice(
        instanceName: json['instance_name'] as String? ?? '',
        hostname: json['hostname'] as String? ?? '',
        port: json['port'] as int? ?? 5900,
        protocol: ProtocolKindLabel.fromRustName(
          json['protocol'] as String? ?? 'AppleScreenSharing',
        ),
      );

  RemoteDevice toRemoteDevice() => RemoteDevice(
        id: 'mdns:${protocol.rustName}:$hostname:$port',
        name: instanceName.isEmpty ? hostname : instanceName,
        host: hostname,
        port: port,
        protocol: protocol,
        group: '局域网发现',
        h264Only: true,
      );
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

  Map<String, dynamic> toConnectConfigJson({
    int width = 1920,
    int height = 1080,
    int refreshHz = 60,
  }) =>
      {
        'host': host,
        'port': port,
        'username': username,
        'protocol': protocol.rustName,
        'h264_only': h264Only,
        'width': width,
        'height': height,
        'refresh_hz': refreshHz,
      };
}
