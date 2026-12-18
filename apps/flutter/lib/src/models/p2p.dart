/// 与 Rust `pr_ffi::FfiTunnelPath` 对应的 P2P 数据路径。
enum TunnelPath { direct, relay }

extension TunnelPathInfo on TunnelPath {
  String get displayName => switch (this) {
        TunnelPath.direct => 'UDP P2P 直连',
        TunnelPath.relay => 'TCP 中继',
      };

  String get rustName => switch (this) {
        TunnelPath.direct => 'Direct',
        TunnelPath.relay => 'Relay',
      };

  static TunnelPath fromRustName(String value) => switch (value) {
        'Direct' => TunnelPath.direct,
        'Relay' => TunnelPath.relay,
        _ => TunnelPath.relay,
      };
}

/// 与 Rust `pr_ffi::FfiP2pHostConfig` 对应的主机侧配置。
/// 令牌仅保存在内存并传给内核，不落盘。
class P2pHostConfig {
  const P2pHostConfig({
    required this.server,
    required this.room,
    required this.token,
    required this.target,
    this.punchWindowMs = 1500,
    this.forceRelay = false,
  });

  final String server;
  final String room;
  final String token;
  final String target;
  final int punchWindowMs;
  final bool forceRelay;

  Map<String, dynamic> toJson() => {
        'server': server,
        'room': room,
        'token': token,
        'target': target,
        'punch_window_ms': punchWindowMs,
        'force_relay': forceRelay,
      };
}

/// 与 Rust `pr_ffi::FfiP2pGuestConfig` 对应的访客侧配置。
/// 令牌仅保存在内存并传给内核，不落盘。
class P2pGuestConfig {
  const P2pGuestConfig({
    required this.server,
    required this.room,
    required this.token,
    required this.listen,
    this.punchWindowMs = 1500,
    this.forceRelay = false,
  });

  final String server;
  final String room;
  final String token;
  final String listen;
  final int punchWindowMs;
  final bool forceRelay;

  Map<String, dynamic> toJson() => {
        'server': server,
        'room': room,
        'token': token,
        'listen': listen,
        'punch_window_ms': punchWindowMs,
        'force_relay': forceRelay,
      };
}

/// 与 Rust `pr_ffi::FfiP2pTunnelState` 对应的隧道状态快照。
class P2pTunnelState {
  const P2pTunnelState({
    required this.active,
    required this.path,
    required this.room,
    this.peerAddr,
    this.localListenAddr,
    this.targetAddr,
  });

  final bool active;
  final TunnelPath path;
  final String room;

  /// 成功打洞时的对端 UDP 地址；中继路径为 null。
  final String? peerAddr;

  /// 访客侧实际监听的本地地址；主机侧为 null。
  final String? localListenAddr;

  /// 主机侧被暴露的目标服务地址；访客侧为 null。
  final String? targetAddr;

  factory P2pTunnelState.fromJson(Map<String, dynamic> json) => P2pTunnelState(
        active: json['active'] as bool? ?? false,
        path: TunnelPathInfo.fromRustName(json['path'] as String? ?? 'Relay'),
        room: json['room'] as String? ?? '',
        peerAddr: json['peer_addr'] as String?,
        localListenAddr: json['local_listen_addr'] as String?,
        targetAddr: json['target_addr'] as String?,
      );

  P2pTunnelState copyWith({bool? active}) => P2pTunnelState(
        active: active ?? this.active,
        path: path,
        room: room,
        peerAddr: peerAddr,
        localListenAddr: localListenAddr,
        targetAddr: targetAddr,
      );
}
