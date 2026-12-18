import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:p2p_remote_flutter/src/bridge/frb_pr_ffi_bridge.dart';
import 'package:p2p_remote_flutter/src/bridge/generated/ffi_error.dart';
import 'package:p2p_remote_flutter/src/bridge/pr_ffi_api.dart';
import 'package:p2p_remote_flutter/src/models/device.dart';

String? _findReleaseLibrary() {
  final fileName = Platform.isWindows
      ? 'pr_ffi.dll'
      : Platform.isMacOS
          ? 'libpr_ffi.dylib'
          : 'libpr_ffi.so';
  final sep = Platform.pathSeparator;
  final path = ['..', '..', 'target', 'release', fileName].join(sep);
  return File(path).existsSync() ? path : null;
}

void main() {
  final libraryPath = _findReleaseLibrary();

  test(
    'FrbPrFfiBridge drives the real Rust SessionManager via generated bindings',
    () async {
      final tempDir = Directory.systemTemp.createTempSync('p2p_remote_store_');
      final storePath =
          [tempDir.path, 'devices.json'].join(Platform.pathSeparator);
      final knownHostsPath =
          [tempDir.path, 'known_hosts.json'].join(Platform.pathSeparator);
      final bridge = await FrbPrFfiBridge.initialize(
        externalLibrary: ExternalLibrary.open(libraryPath!),
        deviceStorePath: storePath,
        knownHostsPath: knownHostsPath,
      );

      try {
        final probe = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
        final closedPort = probe.port;
        await probe.close();
        final device = RemoteDevice(
          id: 'integration-rdp',
          name: 'Integration RDP',
          host: '127.0.0.1',
          port: closedPort,
          protocol: ProtocolKind.rdp,
          h264Only: true,
        );

        final sessionId = await bridge.createSession(
          device,
          password: 'memory-only',
          tlsCertSha256Pins: ['00' * 32],
        );
        expect(sessionId, greaterThan(0));

        final collected = <SessionEvent>[];
        final deadline = DateTime.now().add(const Duration(seconds: 5));
        while (DateTime.now().isBefore(deadline)) {
          collected.addAll(await bridge.drainSessionEvents(sessionId));
          if (collected.whereType<SessionDisconnected>().isNotEmpty) break;
          await Future<void>.delayed(const Duration(milliseconds: 50));
        }
        expect(collected.first, isA<SessionConnecting>());
        final disconnected =
            collected.whereType<SessionDisconnected>().firstOrNull;
        expect(disconnected, isNotNull, reason: 'events=$collected');
        expect(
          disconnected!.reason,
          contains('RDP connection to 127.0.0.1:$closedPort failed'),
        );
        expect((await bridge.listSnapshots()).single.connected, isFalse);

        final attached = await bridge.attachExternalTexture(sessionId, 7);
        expect(attached.textureId, 7);
        expect(attached.protocol, ProtocolKind.rdp);
        expect(attached.h264Only, isTrue);

        final resized = await bridge.updateDisplay(sessionId, 2560, 1440, 60);
        expect(resized.width, 2560);
        expect(resized.height, 1440);

        await bridge.sendPointerMove(sessionId, 10, 20);
        await bridge.sendPointerButton(sessionId, 0, true, 10, 20);
        await bridge.sendPointerButton(sessionId, 0, false, 10, 20);
        await bridge.sendScroll(sessionId, 0, 1);
        await bridge.sendKey(sessionId, 0xFFE3, 0, true);
        await bridge.sendKey(sessionId, 0xFFE3, 0, false);

        final snapshots = await bridge.listSnapshots();
        expect(snapshots.single.sessionId, sessionId);
        expect(snapshots.single.textureId, 7);

        await bridge.detachExternalTexture(sessionId);
        expect((await bridge.listSnapshots()).single.textureId, isNull);

        await bridge.closeSession(sessionId);
        expect(await bridge.listSnapshots(), isEmpty);

        await expectLater(
          bridge.startP2pGuest(
            const P2pGuestConfig(
              server: '',
              room: 'demo',
              token: 'secret-token',
              listen: '127.0.0.1:0',
            ),
          ),
          throwsA(isA<FfiError>()),
        );

        expect(await bridge.loadDevices(), isNull);
        const savedDevice = RemoteDevice(
          id: 'integration-win',
          name: 'Integration Win11',
          host: '192.168.1.30',
          port: 3389,
          protocol: ProtocolKind.rdp,
          username: 'alice',
          group: '实验室',
          h264Only: false,
        );
        await bridge.saveDevices(const [savedDevice]);
        expect(File(storePath).existsSync(), isTrue);

        final restored = await bridge.loadDevices();
        expect(restored, isNotNull);
        expect(restored!.single.id, 'integration-win');
        expect(restored.single.name, 'Integration Win11');
        expect(restored.single.host, '192.168.1.30');
        expect(restored.single.port, 3389);
        expect(restored.single.protocol, ProtocolKind.rdp);
        expect(restored.single.username, 'alice');
        expect(restored.single.group, '实验室');
        expect(restored.single.h264Only, isFalse);

        await bridge.saveDevices(const []);
        expect(await bridge.loadDevices(), isEmpty);

        final keyA = [1, 2, 3, 4];
        final keyB = [5, 6, 7, 8];
        expect(File(knownHostsPath).existsSync(), isFalse);

        final unknown = await bridge.verifyHostKey(
          host: 'Mac.local',
          port: 5900,
          publicKeyDer: keyA,
        );
        expect(unknown.trusted, isFalse);
        expect(unknown.isNewHost, isTrue);
        expect(unknown.fingerprintSha256, matches(RegExp(r'^[0-9a-f]{64}$')));
        expect(unknown.previousFingerprintSha256, isNull);

        final pinned = await bridge.trustHostKey(
          host: 'mac.local',
          port: 5900,
          publicKeyDer: keyA,
        );
        expect(pinned.trusted, isTrue);
        expect(pinned.isNewHost, isTrue);
        expect(pinned.fingerprintSha256, unknown.fingerprintSha256);
        expect(File(knownHostsPath).existsSync(), isTrue);

        final matched = await bridge.verifyHostKey(
          host: 'mac.local',
          port: 5900,
          publicKeyDer: keyA,
        );
        expect(matched.trusted, isTrue);
        expect(matched.isNewHost, isFalse);
        expect(matched.fingerprintSha256, pinned.fingerprintSha256);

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
        expect(rotated.fingerprintSha256, mismatch.fingerprintSha256);

        final reloaded = await bridge.verifyHostKey(
          host: 'mac.local',
          port: 5900,
          publicKeyDer: keyB,
        );
        expect(reloaded.trusted, isTrue);
        expect(reloaded.fingerprintSha256, rotated.fingerprintSha256);

        final audioBackend = await bridge.audioBackendName();
        expect(
            audioBackend, isIn(const ['wasapi', 'audiotrack', 'unsupported']));
      } finally {
        tempDir.deleteSync(recursive: true);
      }
    },
    skip: libraryPath == null ? 'pr_ffi release library not built' : false,
  );
}
