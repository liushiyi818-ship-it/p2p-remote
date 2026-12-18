import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:p2p_remote_flutter/src/bridge/pr_ffi_api.dart';
import 'package:p2p_remote_flutter/src/models/device.dart';
import 'package:p2p_remote_flutter/src/ui/device_list_page.dart';
import 'package:p2p_remote_flutter/src/ui/host_trust_dialog.dart';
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
