import 'package:flutter/material.dart';

import 'src/bridge/frb_pr_ffi_bridge.dart';
import 'src/bridge/pr_ffi_api.dart';
import 'src/ui/device_list_page.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  try {
    final bridge = await FrbPrFfiBridge.initialize();
    runApp(P2pRemoteApp(bridge: bridge));
  } catch (e, stackTrace) {
    debugPrint('Failed to initialize pr-ffi: $e\n$stackTrace');
    runApp(BridgeInitErrorApp(error: e.toString()));
  }
}

class P2pRemoteApp extends StatelessWidget {
  const P2pRemoteApp({super.key, required this.bridge});

  final PrFfiBridge bridge;

  @override
  Widget build(BuildContext context) {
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

class BridgeInitErrorApp extends StatelessWidget {
  const BridgeInitErrorApp({super.key, required this.error});

  final String error;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'p2p-remote',
      theme: ThemeData(
        colorSchemeSeed: Colors.blue,
        useMaterial3: true,
      ),
      home: Scaffold(
        body: Center(
          child: Padding(
            padding: const EdgeInsets.all(24),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                const Icon(Icons.error_outline, size: 48),
                const SizedBox(height: 12),
                const Text('Rust 内核加载失败'),
                const SizedBox(height: 8),
                Text(
                  '请先构建 pr-ffi 动态库（cargo build -p pr-ffi --release），'
                  '并确认 pr_ffi.dll / libpr_ffi.so 位于可加载路径。',
                  textAlign: TextAlign.center,
                  style: Theme.of(context).textTheme.bodySmall,
                ),
                const SizedBox(height: 12),
                SelectableText(
                  error,
                  textAlign: TextAlign.center,
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
