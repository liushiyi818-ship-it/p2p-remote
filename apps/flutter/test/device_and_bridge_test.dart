import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:p2p_remote_flutter/src/bridge/pr_ffi_api.dart';
import 'package:p2p_remote_flutter/src/models/device.dart';
import 'package:p2p_remote_flutter/src/ui/device_list_page.dart';
import 'package:p2p_remote_flutter/src/ui/host_trust_dialog.dart';
import 'package:p2p_remote_flutter/src/ui/p2p_page.dart';
import 'package:p2p_remote_flutter/src/ui/settings_page.dart';

void main() {
  test('DiscoveredDevice parses Rust FFI JSON and converts to RemoteDevice', () {
    final item = DiscoveredDevice.fromJson({
      'instance_name': 'Lab Mac',
      'hostname': 'lab-mac.local',
      'port': 5900,
      'protocol': 'AppleScreenSharing',
    });

    expect(item.protocol, ProtocolKind.appleScreenSharing);
    final device = item.toRemoteDevice();
    expect(device.host, 'lab-mac.local');
    expect(device.h264Only, isTrue);
    expect(device.toConnectConfigJson()['protocol'], 'AppleScreenSharing');
  });

  test('MockPrFfiBridge manages session lifecycle, discovery and resize', () async {
    final bridge = MockPrFfiBridge();
    final found = await bridge.discoverLanDevices();
    expect(found, isNotEmpty);

    final sid = await bridge.createSession(found.first.toRemoteDevice());
    final attached = await bridge.attachExternalTexture(sid, 7);
    expect(attached.textureId, 7);

    final resized = await bridge.updateDisplay(sid, 2560, 1440, 60);
    expect(resized.width, 2560);
    expect(resized.height, 1440);

    await bridge.detachExternalTexture(sid);
    final list = await bridge.listSnapshots();
    expect(list.single.textureId, isNull);

    await bridge.closeSession(sid);
    expect(await bridge.listSnapshots(), isEmpty);
  });

  test('P2P configs match Rust FFI JSON and mock tunnels expose direct/relay state',
      () async {
    final hostJson = const P2pHostConfig(
      server: '203.0.113.1:7000',
      room: 'demo',
      token: 'secret-token',
      target: '127.0.0.1:3389',
    ).toJson();
    expect(hostJson['punch_window_ms'], 1500);
    expect(hostJson['force_relay'], isFalse);
    expect(hostJson['target'], '127.0.0.1:3389');

    final guestJson = const P2pGuestConfig(
      server: '203.0.113.1:7000',
      room: 'demo',
      token: 'secret-token',
      listen: '127.0.0.1:0',
      forceRelay: true,
    ).toJson();
    expect(guestJson['listen'], '127.0.0.1:0');
    expect(guestJson['force_relay'], isTrue);

    final parsed = P2pTunnelState.fromJson({
      'active': true,
      'path': 'Direct',
      'room': 'demo',
      'peer_addr': '198.51.100.2:40000',
      'local_listen_addr': '127.0.0.1:13389',
      'target_addr': null,
    });
    expect(parsed.path, TunnelPath.direct);
    expect(parsed.peerAddr, '198.51.100.2:40000');
    expect(parsed.localListenAddr, '127.0.0.1:13389');

    final bridge = MockPrFfiBridge();
    final host = await bridge.startP2pHost(
      const P2pHostConfig(
        server: '203.0.113.1:7000',
        room: 'demo',
        token: 'secret-token',
        target: '127.0.0.1:3389',
      ),
    );
    final hostState = await host.currentState();
    expect(hostState.active, isTrue);
    expect(hostState.path, TunnelPath.direct);
    expect(hostState.targetAddr, '127.0.0.1:3389');
    expect(hostState.peerAddr, isNotNull);

    final guest = await bridge.startP2pGuest(
      const P2pGuestConfig(
        server: '203.0.113.1:7000',
        room: 'demo',
        token: 'secret-token',
        listen: '127.0.0.1:0',
        forceRelay: true,
      ),
    );
    final guestState = await guest.currentState();
    expect(guestState.path, TunnelPath.relay);
    expect(guestState.peerAddr, isNull);
    expect(guestState.localListenAddr, '127.0.0.1:13389');
    expect(await guest.stop(), isTrue);
    expect(await guest.stop(), isFalse);
    expect((await guest.currentState()).active, isFalse);

    expect(await host.stop(), isTrue);
    expect((await host.currentState()).active, isFalse);

    await expectLater(
      bridge.startP2pGuest(
        const P2pGuestConfig(
          server: '203.0.113.1:7000',
          room: 'demo',
          token: '',
          listen: '127.0.0.1:0',
        ),
      ),
      throwsArgumentError,
    );
  });

  testWidgets('DeviceListPage renders demo devices and filters by protocol', (tester) async {
    final bridge = MockPrFfiBridge();
    await tester.pumpWidget(
      MaterialApp(home: DeviceListPage(bridge: bridge)),
    );

    expect(find.text('Mac mini（局域网测试机）'), findsOneWidget);
    expect(find.text('Windows 11 工作站'), findsOneWidget);

    await tester.tap(find.widgetWithText(FilterChip, 'Windows RDP'));
    await tester.pumpAndSettle();

    expect(find.text('Windows 11 工作站'), findsOneWidget);
    expect(find.text('Mac mini（局域网测试机）'), findsNothing);
  });

  testWidgets('P2pPage starts mock guest tunnel and exposes open-session action',
      (tester) async {
    final bridge = MockPrFfiBridge();
    await tester.pumpWidget(MaterialApp(home: P2pPage(bridge: bridge)));

    await tester.enterText(find.byKey(const Key('p2p-server')), '203.0.113.1:7000');
    await tester.enterText(find.byKey(const Key('p2p-room')), 'demo');
    await tester.enterText(find.byKey(const Key('p2p-token')), 'secret-token');

    final startButton = find.byKey(const Key('p2p-start'));
    await tester.ensureVisible(startButton);
    await tester.tap(startButton);
    await tester.pumpAndSettle();

    expect(find.text('隧道已建立'), findsOneWidget);
    expect(find.textContaining('UDP P2P 直连'), findsWidgets);
    expect(find.byKey(const Key('p2p-open-session')), findsOneWidget);
    expect(find.textContaining('本地会话地址：127.0.0.1:13389'), findsOneWidget);

    final stopButton = find.byKey(const Key('p2p-stop'));
    await tester.ensureVisible(stopButton);
    await tester.tap(stopButton);
    await tester.pumpAndSettle();

    expect(find.text('隧道已停止'), findsOneWidget);
    expect(find.textContaining('本地会话地址'), findsNothing);
  });

  testWidgets('SettingsPage updates ClientSettings callback', (tester) async {
    ClientSettings latest = const ClientSettings();
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(
          initialSettings: latest,
          onChanged: (next) => latest = next,
        ),
      ),
    );

    await tester.tap(find.text('默认强制 H.264 4:2:0'));
    await tester.pumpAndSettle();
    expect(latest.defaultH264Only, isFalse);
  });

  testWidgets('showHostTrustDialog displays mismatch warning and returns false on reject',
      (tester) async {
    bool? accepted;
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (ctx) => ElevatedButton(
            onPressed: () async {
              accepted = await showHostTrustDialog(
                ctx,
                host: 'mac.local',
                port: 5900,
                fingerprintSha256: 'new-fp',
                previousFingerprintSha256: 'old-fp',
                status: HostTrustStatus.mismatch,
              );
            },
            child: const Text('open'),
          ),
        ),
      ),
    );

    await tester.tap(find.text('open'));
    await tester.pumpAndSettle();
    expect(find.text('警告：主机指纹已变更'), findsOneWidget);
    expect(find.text('old-fp'), findsOneWidget);

    await tester.tap(find.text('拒绝并断开'));
    await tester.pumpAndSettle();
    expect(accepted, isFalse);
  });
}
