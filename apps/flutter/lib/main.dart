import 'package:flutter/material.dart';

import 'src/bridge/pr_ffi_api.dart';
import 'src/ui/device_list_page.dart';

void main() {
  runApp(const P2pRemoteApp());
}

class P2pRemoteApp extends StatelessWidget {
  const P2pRemoteApp({super.key});

  @override
  Widget build(BuildContext context) {
    final bridge = MockPrFfiBridge();
    return MaterialApp(
      title: 'p2p-remote',
      theme: ThemeData(
        colorSchemeSeed: Colors.blue,
        useMaterial3: true,
      ),
      home: DeviceListPage(bridge: bridge),
    );
  }
}
