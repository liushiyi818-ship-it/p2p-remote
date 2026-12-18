import 'package:flutter/material.dart';

import '../bridge/pr_ffi_api.dart';

/// 主机公钥 TOFU（Trust On First Use）校验状态，与 `pr_apple::known_hosts::HostKeyStatus` 对齐。
enum HostTrustStatus {
  /// 首次连接该主机，需用户确认信任并固定 SHA-256 指纹。
  newHost,

  /// 指纹与本地 `known_hosts.json` 不一致（可能发生中间人攻击或目标机重装）。
  mismatch,
}

/// 展示首次连接或指纹变更的确认弹窗；返回 `true` 表示用户明确同意信任并继续。
Future<bool> showHostTrustDialog(
  BuildContext context, {
  required String host,
  required int port,
  required String fingerprintSha256,
  required HostTrustStatus status,
  String? previousFingerprintSha256,
}) async {
  final isMismatch = status == HostTrustStatus.mismatch;
  final result = await showDialog<bool>(
    context: context,
    barrierDismissible: false,
    builder: (ctx) => AlertDialog(
      icon: Icon(
        isMismatch ? Icons.warning_amber_rounded : Icons.verified_user_outlined,
        color: isMismatch ? Colors.red : Theme.of(ctx).colorScheme.primary,
        size: 32,
      ),
      title: Text(isMismatch ? '警告：主机指纹已变更' : '首次连接主机确认'),
      content: SingleChildScrollView(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text('目标地址：$host:$port'),
            const SizedBox(height: 8),
            Text(
              isMismatch
                  ? '该主机当前公钥指纹与本地记录不一致，可能存在中间人拦截或远端重装系统。'
                  : '确认信任该主机的公钥指纹？信任后将写入本地 known_hosts 记录。',
            ),
            const SizedBox(height: 12),
            const Text('当前 SHA-256 指纹：',
                style: TextStyle(fontWeight: FontWeight.w600)),
            SelectableText(
              fingerprintSha256,
              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            ),
            if (isMismatch && previousFingerprintSha256 != null) ...[
              const SizedBox(height: 8),
              const Text('已记录指纹：',
                  style: TextStyle(fontWeight: FontWeight.w600)),
              SelectableText(
                previousFingerprintSha256,
                style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
              ),
            ],
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(ctx).pop(false),
          child: const Text('拒绝并断开'),
        ),
        FilledButton(
          style: isMismatch
              ? FilledButton.styleFrom(backgroundColor: Colors.red)
              : null,
          onPressed: () => Navigator.of(ctx).pop(true),
          child: Text(isMismatch ? '仍要更新并信任' : '信任并连接'),
        ),
      ],
    ),
  );
  return result ?? false;
}

/// 校验主机公钥并在首次连接或指纹变更时弹出确认；用户同意后写入 known_hosts。
///
/// 返回 `true` 表示已信任（原本已固定或用户明确确认并保存）。
Future<bool> verifyAndConfirmHostTrust(
  BuildContext context, {
  required PrFfiBridge bridge,
  required String host,
  required int port,
  required List<int> publicKeyDer,
}) async {
  final check = await bridge.verifyHostKey(
    host: host,
    port: port,
    publicKeyDer: publicKeyDer,
  );
  if (check.trusted) return true;
  if (!context.mounted) return false;
  final accepted = await showHostTrustDialog(
    context,
    host: host,
    port: port,
    fingerprintSha256: check.fingerprintSha256,
    previousFingerprintSha256: check.previousFingerprintSha256,
    status:
        check.isNewHost ? HostTrustStatus.newHost : HostTrustStatus.mismatch,
  );
  if (!accepted) return false;
  final trusted = await bridge.trustHostKey(
    host: host,
    port: port,
    publicKeyDer: publicKeyDer,
  );
  return trusted.trusted;
}
