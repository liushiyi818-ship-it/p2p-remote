import 'dart:convert';
import 'dart:ui' as ui;

import 'package:crypto/crypto.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:p2p_remote_flutter/src/bridge/pr_ffi_api.dart';
import 'package:p2p_remote_flutter/src/models/device.dart';
import 'package:p2p_remote_flutter/src/ui/device_list_page.dart';
import 'package:p2p_remote_flutter/src/ui/host_trust_dialog.dart';
import 'package:p2p_remote_flutter/src/ui/keysym.dart';
import 'package:p2p_remote_flutter/src/ui/p2p_page.dart';
import 'package:p2p_remote_flutter/src/ui/session_page.dart';
import 'package:p2p_remote_flutter/src/ui/settings_page.dart';

void main() {
  test('DiscoveredDevice parses Rust FFI JSON and converts to RemoteDevice',
      () {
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

  test('MockPrFfiBridge manages session lifecycle, discovery and resize',
      () async {
    final bridge = MockPrFfiBridge();
    final found = await bridge.discoverLanDevices();
    expect(found, isNotEmpty);

    final sid = await bridge.createSession(
      found.first.toRemoteDevice(),
      password: 'memory-only',
      tlsCertSha256Pins: const ['aa'],
    );
    final events = await bridge.drainSessionEvents(sid);
    expect(events, hasLength(2));
    expect(events.first, isA<SessionConnecting>());
    final connected = events.last as SessionConnected;
    expect((connected.width, connected.height), (1920, 1080));
    expect(await bridge.drainSessionEvents(sid), isEmpty);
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
    await expectLater(
      bridge.drainSessionEvents(sid),
      throwsStateError,
    );
  });

  testWidgets(
      'SessionPage prompts for credentials, polls events and shows disconnect reason',
      (tester) async {
    final bridge = MockPrFfiBridge();
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => ElevatedButton(
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => SessionPage(
                    device: const RemoteDevice(
                      id: 'lab-vnc',
                      name: '实验室 VNC',
                      host: '192.168.1.40',
                      port: 5900,
                      protocol: ProtocolKind.vnc,
                    ),
                    bridge: bridge,
                  ),
                ),
              );
            },
            child: const Text('open-session'),
          ),
        ),
      ),
    );

    await tester.tap(find.text('open-session'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('连接 实验室 VNC'), findsOneWidget);

    await tester.enterText(find.byKey(const Key('session-password')), 'secret');
    await tester.enterText(find.byKey(const Key('session-pin')), 'ab' * 32);
    await tester.tap(find.byKey(const Key('session-connect')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump();

    expect(find.text('已连接'), findsOneWidget);

    final player = bridge.openedAudioPlayers.single;
    bridge.emitSessionEvent(
        1, const SessionAudioVolume(left: 1000, right: 2000));
    bridge.emitSessionEvent(1, const SessionAudioPitch(pitch: 0x18000));
    bridge.emitSessionEvent(
      1,
      const SessionAudioPcm(
        sampleRate: 48000,
        channels: 2,
        timestamp: 42,
        pcm: [1, -2, 3, -4],
      ),
    );
    bridge.emitSessionEvent(1, const SessionAudioClose());
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump();
    expect(player.volumeSets.single.left, 1000);
    expect(player.volumeSets.single.right, 2000);
    expect(player.pitchSets.single, 0x18000);
    expect(player.pcmWrites.single, [1, -2, 3, -4]);
    expect(player.flushCount, 1);

    bridge.emitSessionEvent(
      1,
      const SessionDisconnected('RDP TLS certificate SHA-256 mismatch: got ab'),
    );
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump();

    expect(find.text('连接已断开'), findsOneWidget);
    expect(find.textContaining('SHA-256 mismatch'), findsOneWidget);

    await tester
        .pumpWidget(MaterialApp(key: UniqueKey(), home: const SizedBox()));
    await tester.pump();
    expect(player.isClosed, isTrue);
  });

  testWidgets(
      'SessionPage fullscreen hides toolbars and restores them via handle and exit',
      (tester) async {
    final bridge = MockPrFfiBridge();
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => ElevatedButton(
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => SessionPage(
                    device: const RemoteDevice(
                      id: 'fullscreen-rdp',
                      name: 'Fullscreen RDP',
                      host: '192.168.1.45',
                      port: 3389,
                      protocol: ProtocolKind.rdp,
                    ),
                    bridge: bridge,
                  ),
                ),
              );
            },
            child: const Text('open-fullscreen-session'),
          ),
        ),
      ),
    );

    await tester.tap(find.text('open-fullscreen-session'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('session-connect')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump();
    expect(find.text('已连接'), findsOneWidget);
    expect(find.byKey(const Key('session-controls-handle')), findsNothing);

    await tester.tap(find.text('全屏'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.byKey(const Key('session-controls-handle')), findsOneWidget);
    expect(
      tester
          .widget<AnimatedSlide>(find.byKey(const Key('session-top-bar')))
          .offset,
      isNot(Offset.zero),
    );
    expect(
      tester
          .widget<AnimatedSlide>(find.byKey(const Key('session-bottom-dock')))
          .offset,
      isNot(Offset.zero),
    );

    await tester.tap(find.byKey(const Key('session-controls-handle')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.byKey(const Key('session-controls-handle')), findsNothing);
    expect(
      tester
          .widget<AnimatedSlide>(find.byKey(const Key('session-top-bar')))
          .offset,
      Offset.zero,
    );
    expect(find.byKey(const Key('session-fullscreen-exit')), findsOneWidget);

    await tester.pump(const Duration(seconds: 4, milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.byKey(const Key('session-controls-handle')), findsOneWidget);

    await tester.tap(find.byKey(const Key('session-controls-handle')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.tap(find.byKey(const Key('session-fullscreen-exit')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(find.byKey(const Key('session-controls-handle')), findsNothing);
    expect(
      tester
          .widget<AnimatedSlide>(find.byKey(const Key('session-top-bar')))
          .offset,
      Offset.zero,
    );
    expect(
      tester
          .widget<AnimatedSlide>(find.byKey(const Key('session-bottom-dock')))
          .offset,
      Offset.zero,
    );
    expect(find.text('全屏'), findsOneWidget);

    await tester
        .pumpWidget(MaterialApp(key: UniqueKey(), home: const SizedBox()));
    await tester.pump();
  });

  test('keysym helpers map physical keys and literal text', () {
    expect(keysymForLogicalKey(LogicalKeyboardKey.arrowLeft), 0xFF51);
    expect(keysymForLogicalKey(LogicalKeyboardKey.controlLeft), 0xFFE3);
    expect(keysymForLogicalKey(LogicalKeyboardKey.f12), 0xFFC9);
    expect(keysymForLogicalKey(LogicalKeyboardKey.keyA), isNull);
    expect(keysymForCharacter('a'), 0x61);
    expect(keysymForCharacter('A'), 0x41);
    expect(keysymForCharacter('中'), unicodeKeysymOffset + 0x4E2D);
    expect(keysymForCharacter('\n'), isNull);
    expect(keysymForLogicalKeyLabel('C'), 0x63);
    expect(keysymForLogicalKeyLabel(' '), 0x20);
    expect(
      textToKeysyms('A中\n', unicodeAscii: true).toList(),
      [unicodeKeysymOffset + 0x41, unicodeKeysymOffset + 0x4E2D, 0xFF0D],
    );
    expect(
      textToKeysyms('a!\t', unicodeAscii: false).toList(),
      [0x61, 0x21, 0xFF09],
    );
  });

  test('applyFramePatch merges pixels and rejects invalid regions', () {
    final buffer = Uint8List(3 * 2 * 4);
    expect(
      applyFramePatch(
        buffer,
        3,
        2,
        SessionFramePatch(
          x: 1,
          y: 0,
          width: 2,
          height: 2,
          rgba: Uint8List.fromList([
            1, 2, 3, 4, 5, 6, 7, 8, //
            9, 10, 11, 12, 13, 14, 15, 16, //
          ]),
        ),
      ),
      isTrue,
    );
    expect(buffer.sublist(4, 12), [1, 2, 3, 4, 5, 6, 7, 8]);
    expect(buffer.sublist(16, 24), [9, 10, 11, 12, 13, 14, 15, 16]);
    expect(
      applyFramePatch(
        buffer,
        3,
        2,
        SessionFramePatch(
          x: 0,
          y: 1,
          width: 3,
          height: 1,
          rgba: Uint8List.fromList([
            21, 22, 23, 24, 25, 26, 27, 28, //
            29, 30, 31, 32, //
          ]),
        ),
      ),
      isTrue,
    );
    expect(
      buffer.sublist(12, 24),
      [21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32],
    );

    final snapshot = Uint8List.fromList(buffer);
    expect(
      applyFramePatch(
        buffer,
        3,
        2,
        SessionFramePatch(
          x: 2,
          y: 1,
          width: 2,
          height: 1,
          rgba: Uint8List(8),
        ),
      ),
      isFalse,
    );
    expect(
      applyFramePatch(
        buffer,
        3,
        2,
        SessionFramePatch(
          x: 0,
          y: 0,
          width: 1,
          height: 1,
          rgba: Uint8List(3),
        ),
      ),
      isFalse,
    );
    expect(
      applyFramePatch(
        buffer,
        4,
        2,
        SessionFramePatch(
          x: 0,
          y: 0,
          width: 1,
          height: 1,
          rgba: Uint8List(4),
        ),
      ),
      isFalse,
    );
    expect(buffer, snapshot);
  });

  testWidgets('SessionPage renders remote framebuffer frames as RawImage',
      (tester) async {
    final bridge = MockPrFfiBridge();
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => ElevatedButton(
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => SessionPage(
                    device: const RemoteDevice(
                      id: 'frame-vnc',
                      name: 'Frame VNC',
                      host: '192.168.1.41',
                      port: 5900,
                      protocol: ProtocolKind.vnc,
                    ),
                    bridge: bridge,
                  ),
                ),
              );
            },
            child: const Text('open-frame-session'),
          ),
        ),
      ),
    );

    await tester.tap(find.text('open-frame-session'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('session-connect')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump();
    expect(find.text('已连接'), findsOneWidget);

    bridge.emitSessionEvent(
      1,
      SessionFrame(
        width: 2,
        height: 2,
        rgba: Uint8List.fromList([
          255, 0, 0, 255, //
          0, 255, 0, 255, //
          0, 0, 255, 255, //
          255, 255, 255, 255, //
        ]),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.runAsync(() async {
      for (var i = 0; i < 50 && find.byType(RawImage).evaluate().isEmpty; i++) {
        await Future<void>.delayed(const Duration(milliseconds: 10));
        await tester.pump();
      }
    });
    await tester.pump();
    final rawImage = tester.widget<RawImage>(find.byType(RawImage));
    expect(rawImage.image?.width, 2);
    expect(rawImage.image?.height, 2);
    expect(find.text('已连接'), findsNothing);

    Future<Uint8List?> readPixels() async {
      final image = tester.widget<RawImage>(find.byType(RawImage)).image;
      if (image == null) return null;
      final data = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
      return data?.buffer.asUint8List();
    }

    const initialPixels = [
      255, 0, 0, 255, //
      0, 255, 0, 255, //
      0, 0, 255, 255, //
      255, 255, 255, 255, //
    ];
    Uint8List? pixels;
    await tester.runAsync(() async {
      pixels = await readPixels();
    });
    expect(pixels, initialPixels);

    bridge.emitSessionEvent(
      1,
      SessionFramePatch(
        x: 1,
        y: 0,
        width: 1,
        height: 1,
        rgba: Uint8List.fromList([10, 20, 30, 255]),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    await tester.runAsync(() async {
      for (var i = 0; i < 50; i++) {
        await Future<void>.delayed(const Duration(milliseconds: 10));
        await tester.pump();
        final current = await readPixels();
        if (current != null && current[4] == 10) {
          pixels = current;
          break;
        }
      }
    });
    await tester.pump();
    expect(pixels, [
      255, 0, 0, 255, //
      10, 20, 30, 255, //
      0, 0, 255, 255, //
      255, 255, 255, 255, //
    ]);

    await tester
        .pumpWidget(MaterialApp(key: UniqueKey(), home: const SizedBox()));
    await tester.pump();
  });

  testWidgets(
      'SessionPage forwards hardware keys, scroll wheel and software text input',
      (tester) async {
    final bridge = MockPrFfiBridge();
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => ElevatedButton(
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => SessionPage(
                    device: const RemoteDevice(
                      id: 'input-rdp',
                      name: 'Input RDP',
                      host: '192.168.1.42',
                      port: 3389,
                      protocol: ProtocolKind.rdp,
                    ),
                    bridge: bridge,
                  ),
                ),
              );
            },
            child: const Text('open-input-session'),
          ),
        ),
      ),
    );

    await tester.tap(find.text('open-input-session'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('session-connect')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump();
    expect(find.text('已连接'), findsOneWidget);

    await tester.sendKeyDownEvent(
      LogicalKeyboardKey.keyA,
      character: 'a',
      physicalKey: PhysicalKeyboardKey.keyA,
    );
    await tester.sendKeyUpEvent(
      LogicalKeyboardKey.keyA,
      physicalKey: PhysicalKeyboardKey.keyA,
    );
    await tester.sendKeyDownEvent(
      LogicalKeyboardKey.shiftLeft,
      physicalKey: PhysicalKeyboardKey.shiftLeft,
    );
    await tester.sendKeyUpEvent(
      LogicalKeyboardKey.shiftLeft,
      physicalKey: PhysicalKeyboardKey.shiftLeft,
    );
    await tester.sendKeyDownEvent(
      LogicalKeyboardKey.controlLeft,
      physicalKey: PhysicalKeyboardKey.controlLeft,
    );
    await tester.sendKeyDownEvent(
      LogicalKeyboardKey.keyC,
      physicalKey: PhysicalKeyboardKey.keyC,
    );
    await tester.sendKeyUpEvent(
      LogicalKeyboardKey.keyC,
      physicalKey: PhysicalKeyboardKey.keyC,
    );
    await tester.sendKeyUpEvent(
      LogicalKeyboardKey.controlLeft,
      physicalKey: PhysicalKeyboardKey.controlLeft,
    );
    await tester.sendEventToBinding(
      const PointerScrollEvent(
        position: Offset(400, 300),
        scrollDelta: Offset(0, 120),
      ),
    );
    await tester.pump();
    expect(
      bridge.sentKeys.map((e) => (e.keysym, e.pressed)).toList(),
      [
        (0x61, true),
        (0x61, false),
        (0xFFE1, true),
        (0xFFE1, false),
        (0xFFE3, true),
        (0x63, true),
        (0x63, false),
        (0xFFE3, false),
      ],
    );
    expect(bridge.sentScrolls.single, (sessionId: 1, dx: 0, dy: 120));

    await tester.tap(find.byKey(const Key('session-send-text')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('session-text-input')), 'A中');
    await tester.tap(find.byKey(const Key('session-text-send')));
    await tester.pumpAndSettle();
    expect(
      bridge.sentKeys.skip(8).map((e) => (e.keysym, e.pressed)).toList(),
      [
        (unicodeKeysymOffset + 0x41, true),
        (unicodeKeysymOffset + 0x41, false),
        (unicodeKeysymOffset + 0x4E2D, true),
        (unicodeKeysymOffset + 0x4E2D, false),
      ],
    );

    await tester.sendKeyDownEvent(
      LogicalKeyboardKey.keyB,
      character: 'b',
      physicalKey: PhysicalKeyboardKey.keyB,
    );
    await tester
        .pumpWidget(MaterialApp(key: UniqueKey(), home: const SizedBox()));
    await tester.pump();
    expect(
      bridge.sentKeys.last,
      (sessionId: 1, keysym: 0x62, pressed: false),
    );
  });

  testWidgets('SessionPage syncs remote clipboard and sends local clipboard',
      (tester) async {
    final bridge = MockPrFfiBridge();
    var platformClipboard = '';
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.getData') {
        return <String, dynamic>{'text': platformClipboard};
      }
      if (call.method == 'Clipboard.setData') {
        final args = call.arguments as Map<Object?, Object?>?;
        platformClipboard = (args?['text'] as String?) ?? '';
        return null;
      }
      return null;
    });
    addTearDown(() {
      messenger.setMockMethodCallHandler(SystemChannels.platform, null);
    });

    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => ElevatedButton(
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => SessionPage(
                    device: const RemoteDevice(
                      id: 'clipboard-vnc',
                      name: 'Clipboard VNC',
                      host: '192.168.1.43',
                      port: 5900,
                      protocol: ProtocolKind.vnc,
                    ),
                    bridge: bridge,
                  ),
                ),
              );
            },
            child: const Text('open-clipboard-session'),
          ),
        ),
      ),
    );

    await tester.tap(find.text('open-clipboard-session'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('session-connect')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump();
    expect(find.text('已连接'), findsOneWidget);

    bridge.emitSessionEvent(1, const SessionClipboardText('remote clip'));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump();
    expect(platformClipboard, 'remote clip');
    expect(find.textContaining('远端剪贴板已同步'), findsOneWidget);

    platformClipboard = 'local clip';
    await tester.tap(find.byKey(const Key('session-send-clipboard')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));
    expect(
      bridge.sentClipboardTexts.single,
      (sessionId: 1, text: 'local clip'),
    );

    platformClipboard = '';
    await tester.tap(find.byKey(const Key('session-send-clipboard')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));
    expect(bridge.sentClipboardTexts, hasLength(1));
    expect(find.text('本地剪贴板为空'), findsOneWidget);

    await tester
        .pumpWidget(MaterialApp(key: UniqueKey(), home: const SizedBox()));
    await tester.pump();
  });

  testWidgets(
      'SessionPage confirms unknown host certificate via TOFU and reconnects with pin',
      (tester) async {
    final bridge = MockPrFfiBridge();
    final certDer = utf8.encode('tofu-rdp-cert-der');
    final fingerprint = sha256.convert(certDer).toString();
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => ElevatedButton(
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => SessionPage(
                    device: const RemoteDevice(
                      id: 'tofu-rdp',
                      name: 'TOFU RDP',
                      host: '192.168.1.50',
                      port: 3389,
                      protocol: ProtocolKind.rdp,
                    ),
                    bridge: bridge,
                  ),
                ),
              );
            },
            child: const Text('open-tofu-session'),
          ),
        ),
      ),
    );

    await tester.tap(find.text('open-tofu-session'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    await tester.enterText(find.byKey(const Key('session-password')), 'secret');
    await tester.tap(find.byKey(const Key('session-connect')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump();
    expect(find.text('已连接'), findsOneWidget);
    expect(bridge.createdSessionPins, hasLength(1));
    expect(bridge.createdSessionPins.single, isEmpty);

    bridge.emitSessionEvent(
      1,
      SessionHostCertificate(
        certificateDer: certDer,
        fingerprintSha256: fingerprint,
      ),
    );
    bridge.emitSessionEvent(
      1,
      const SessionDisconnected('RDP server certificate is not trusted'),
    );
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pumpAndSettle();
    expect(find.text('首次连接主机确认'), findsOneWidget);

    await tester.tap(find.text('信任并连接'));
    await tester.pumpAndSettle();
    expect(find.text('首次连接主机确认'), findsNothing);
    expect(find.text('已连接'), findsOneWidget);
    expect(bridge.createdSessionPins, hasLength(2));
    expect(bridge.createdSessionPins.last, [fingerprint]);
    final check = await bridge.verifyHostKey(
      host: '192.168.1.50',
      port: 3389,
      publicKeyDer: certDer,
    );
    expect(check.trusted, isTrue);
    expect(check.fingerprintSha256, fingerprint);
    await tester.pumpWidget(const MaterialApp(home: SizedBox()));
  });

  testWidgets('SessionPage aborts when host certificate trust is rejected',
      (tester) async {
    final bridge = MockPrFfiBridge();
    final certDer = utf8.encode('rejected-tofu-cert');
    final fingerprint = sha256.convert(certDer).toString();
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) => ElevatedButton(
            onPressed: () {
              Navigator.of(context).push(
                MaterialPageRoute<void>(
                  builder: (_) => SessionPage(
                    device: const RemoteDevice(
                      id: 'reject-rdp',
                      name: 'Reject RDP',
                      host: '192.168.1.51',
                      port: 3389,
                      protocol: ProtocolKind.rdp,
                    ),
                    bridge: bridge,
                  ),
                ),
              );
            },
            child: const Text('open-reject-session'),
          ),
        ),
      ),
    );

    await tester.tap(find.text('open-reject-session'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byKey(const Key('session-connect')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pump();
    expect(find.text('已连接'), findsOneWidget);

    bridge.emitSessionEvent(
      1,
      SessionHostCertificate(
        certificateDer: certDer,
        fingerprintSha256: fingerprint,
      ),
    );
    bridge.emitSessionEvent(
      1,
      const SessionDisconnected('RDP server certificate is not trusted'),
    );
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pumpAndSettle();
    expect(find.text('首次连接主机确认'), findsOneWidget);

    await tester.tap(find.text('拒绝并断开'));
    await tester.pumpAndSettle();
    expect(find.text('连接已断开'), findsOneWidget);
    expect(find.textContaining('未信任主机证书'), findsOneWidget);
    expect(bridge.createdSessionPins, hasLength(1));
    final check = await bridge.verifyHostKey(
      host: '192.168.1.51',
      port: 3389,
      publicKeyDer: certDer,
    );
    expect(check.trusted, isFalse);
    await tester.pumpWidget(const MaterialApp(home: SizedBox()));
  });

  test('MockPrFfiBridge persists device library via load/save', () async {
    final bridge = MockPrFfiBridge();
    expect(await bridge.loadDevices(), isNull);

    const saved = RemoteDevice(
      id: 'lab-win',
      name: '实验室 Win11',
      host: '192.168.1.20',
      port: 3389,
      protocol: ProtocolKind.rdp,
      username: 'alice',
      group: '实验室',
    );
    await bridge.saveDevices(const [saved]);
    final restored = await bridge.loadDevices();
    expect(restored, isNotNull);
    expect(restored!.single.id, 'lab-win');
    expect(restored.single.host, '192.168.1.20');
    expect(restored.single.protocol, ProtocolKind.rdp);
    expect(restored.single.username, 'alice');
    expect(restored.single.group, '实验室');

    await bridge.saveDevices(const []);
    expect(await bridge.loadDevices(), isEmpty);
  });

  test('MockPrFfiBridge verifies, pins and rotates host keys via TOFU',
      () async {
    final bridge = MockPrFfiBridge();
    final keyA = utf8.encode('pubkey-der-a');
    final keyB = utf8.encode('pubkey-der-b');

    final first = await bridge.verifyHostKey(
      host: 'Mac.local',
      port: 5900,
      publicKeyDer: keyA,
    );
    expect(first.trusted, isFalse);
    expect(first.isNewHost, isTrue);
    expect(first.fingerprintSha256, matches(RegExp(r'^[0-9a-f]{64}$')));
    expect(first.previousFingerprintSha256, isNull);

    final pinned = await bridge.trustHostKey(
      host: 'mac.local',
      port: 5900,
      publicKeyDer: keyA,
    );
    expect(pinned.trusted, isTrue);
    expect(pinned.isNewHost, isTrue);
    expect(pinned.fingerprintSha256, first.fingerprintSha256);

    final matched = await bridge.verifyHostKey(
      host: 'mac.local',
      port: 5900,
      publicKeyDer: keyA,
    );
    expect(matched.trusted, isTrue);
    expect(matched.isNewHost, isFalse);

    final mismatch = await bridge.verifyHostKey(
      host: 'mac.local',
      port: 5900,
      publicKeyDer: keyB,
    );
    expect(mismatch.trusted, isFalse);
    expect(mismatch.isNewHost, isFalse);
    expect(mismatch.previousFingerprintSha256, pinned.fingerprintSha256);

    final rotated = await bridge.trustHostKey(
      host: 'mac.local',
      port: 5900,
      publicKeyDer: keyB,
    );
    expect(rotated.trusted, isTrue);
    expect(rotated.isNewHost, isFalse);
    expect(rotated.previousFingerprintSha256, pinned.fingerprintSha256);
    expect(
      (await bridge.verifyHostKey(
        host: 'mac.local',
        port: 5900,
        publicKeyDer: keyB,
      ))
          .trusted,
      isTrue,
    );
  });

  test('MockPrFfiBridge exposes audio backend and enforces player lifecycle',
      () async {
    final bridge = MockPrFfiBridge();
    expect(await bridge.audioBackendName(), 'mock');

    final player = await bridge.openAudioPlayer();
    final initial = await player.volume();
    expect(initial.left, 65535);
    expect(initial.right, 65535);
    expect(await player.pitch(), 0x10000);

    await player.setVolume(const AudioVolumeLevel(left: 32768, right: 0));
    final updated = await player.volume();
    expect(updated.left, 32768);
    expect(updated.right, 0);

    await expectLater(
      player.setVolume(const AudioVolumeLevel(left: 70000, right: 0)),
      throwsRangeError,
    );
    expect((await player.volume()).left, 32768);

    await player.setPitch(0x20000);
    expect(await player.pitch(), 0x20000);
    await expectLater(player.setPitch(-1), throwsRangeError);
    await expectLater(player.setPitch(0x100000000), throwsRangeError);
    expect(await player.pitch(), 0x20000);

    await player.writePcm(
      sampleRate: 48000,
      channels: 2,
      timestamp: 1000,
      pcm: [0, 1, -1, 2],
    );
    await player.writePcm(
      sampleRate: 0,
      channels: 2,
      timestamp: 0,
      pcm: const [],
    );
    await expectLater(
      player.writePcm(
        sampleRate: 0,
        channels: 2,
        timestamp: 0,
        pcm: [1, 2],
      ),
      throwsArgumentError,
    );
    await expectLater(
      player.writePcm(
        sampleRate: 48000,
        channels: 2,
        timestamp: 0,
        pcm: [1],
      ),
      throwsArgumentError,
    );
    await expectLater(
      player.writePcm(
        sampleRate: 48000,
        channels: 2,
        timestamp: 0,
        pcm: [40000, 0],
      ),
      throwsRangeError,
    );

    await player.flush();
    expect(await player.close(), isTrue);
    expect(await player.close(), isFalse);
    await player.flush();

    await expectLater(
      player.writePcm(
        sampleRate: 48000,
        channels: 2,
        timestamp: 0,
        pcm: [1, 2],
      ),
      throwsStateError,
    );

    await player.setVolume(const AudioVolumeLevel(left: 1, right: 2));
    expect((await player.volume()).left, 1);
  });

  test(
      'P2P configs match Rust FFI JSON and mock tunnels expose direct/relay state',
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

  testWidgets('DeviceListPage renders demo devices and filters by protocol',
      (tester) async {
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

  testWidgets('DeviceListPage restores persisted devices and persists deletion',
      (tester) async {
    final bridge = MockPrFfiBridge();
    await bridge.saveDevices(const [
      RemoteDevice(
        id: 'saved-rdp',
        name: '已保存的办公室 PC',
        host: '10.0.0.8',
        port: 3389,
        protocol: ProtocolKind.rdp,
        group: '办公室',
      ),
    ]);
    await tester.pumpWidget(
      MaterialApp(home: DeviceListPage(bridge: bridge)),
    );
    await tester.pumpAndSettle();

    expect(find.text('已保存的办公室 PC'), findsOneWidget);
    expect(find.text('Mac mini（局域网测试机）'), findsNothing);

    await tester.tap(find.byIcon(Icons.delete_outline));
    await tester.pumpAndSettle();

    expect(find.text('已保存的办公室 PC'), findsNothing);
    expect(await bridge.loadDevices(), isEmpty);
  });

  testWidgets(
      'P2pPage starts mock guest tunnel and exposes open-session action',
      (tester) async {
    final bridge = MockPrFfiBridge();
    await tester.pumpWidget(MaterialApp(home: P2pPage(bridge: bridge)));

    await tester.enterText(
        find.byKey(const Key('p2p-server')), '203.0.113.1:7000');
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

  testWidgets(
      'showHostTrustDialog displays mismatch warning and returns false on reject',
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

  testWidgets('verifyAndConfirmHostTrust pins new host and rejects mismatch',
      (tester) async {
    final bridge = MockPrFfiBridge();
    final keyA = utf8.encode('pubkey-der-a');
    final keyB = utf8.encode('pubkey-der-b');
    bool? accepted;

    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (ctx) => Column(
            children: [
              ElevatedButton(
                onPressed: () async {
                  accepted = await verifyAndConfirmHostTrust(
                    ctx,
                    bridge: bridge,
                    host: 'mac.local',
                    port: 5900,
                    publicKeyDer: keyA,
                  );
                },
                child: const Text('trust-a'),
              ),
              ElevatedButton(
                onPressed: () async {
                  accepted = await verifyAndConfirmHostTrust(
                    ctx,
                    bridge: bridge,
                    host: 'mac.local',
                    port: 5900,
                    publicKeyDer: keyB,
                  );
                },
                child: const Text('trust-b'),
              ),
            ],
          ),
        ),
      ),
    );

    await tester.tap(find.text('trust-a'));
    await tester.pumpAndSettle();
    expect(find.text('首次连接主机确认'), findsOneWidget);
    await tester.tap(find.text('信任并连接'));
    await tester.pumpAndSettle();
    expect(accepted, isTrue);
    final pinned = await bridge.verifyHostKey(
      host: 'mac.local',
      port: 5900,
      publicKeyDer: keyA,
    );
    expect(pinned.trusted, isTrue);

    await tester.tap(find.text('trust-b'));
    await tester.pumpAndSettle();
    expect(find.text('警告：主机指纹已变更'), findsOneWidget);
    expect(find.text(pinned.fingerprintSha256), findsOneWidget);
    await tester.tap(find.text('拒绝并断开'));
    await tester.pumpAndSettle();
    expect(accepted, isFalse);

    final mismatch = await bridge.verifyHostKey(
      host: 'mac.local',
      port: 5900,
      publicKeyDer: keyB,
    );
    expect(mismatch.trusted, isFalse);
    expect(mismatch.previousFingerprintSha256, pinned.fingerprintSha256);
    expect(
      (await bridge.verifyHostKey(
        host: 'mac.local',
        port: 5900,
        publicKeyDer: keyA,
      ))
          .trusted,
      isTrue,
    );
  });
}
