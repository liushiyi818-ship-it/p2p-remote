import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:p2p_remote_flutter/src/bridge/pr_ffi_api.dart';
import 'package:p2p_remote_flutter/src/models/device.dart';
import 'package:p2p_remote_flutter/src/ui/device_list_page.dart';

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
}
