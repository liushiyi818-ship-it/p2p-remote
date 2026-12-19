import 'package:flutter/services.dart';

/// X11 keysym 中用于任意 Unicode 字符的编码偏移（`0x0100_0000 + codepoint`）。
const int unicodeKeysymOffset = 0x01000000;

/// 将逻辑按键映射为 X11 keysym（供 RDP/VNC 输入转发共用）。
int? keysymForLogicalKey(LogicalKeyboardKey key) => switch (key) {
      LogicalKeyboardKey.escape => 0xFF1B,
      LogicalKeyboardKey.tab => 0xFF09,
      LogicalKeyboardKey.enter => 0xFF0D,
      LogicalKeyboardKey.numpadEnter => 0xFF8D,
      LogicalKeyboardKey.backspace => 0xFF08,
      LogicalKeyboardKey.delete => 0xFFFF,
      LogicalKeyboardKey.insert => 0xFF63,
      LogicalKeyboardKey.home => 0xFF50,
      LogicalKeyboardKey.end => 0xFF57,
      LogicalKeyboardKey.pageUp => 0xFF55,
      LogicalKeyboardKey.pageDown => 0xFF56,
      LogicalKeyboardKey.arrowLeft => 0xFF51,
      LogicalKeyboardKey.arrowUp => 0xFF52,
      LogicalKeyboardKey.arrowRight => 0xFF53,
      LogicalKeyboardKey.arrowDown => 0xFF54,
      LogicalKeyboardKey.shiftLeft => 0xFFE1,
      LogicalKeyboardKey.shiftRight => 0xFFE2,
      LogicalKeyboardKey.controlLeft => 0xFFE3,
      LogicalKeyboardKey.controlRight => 0xFFE4,
      LogicalKeyboardKey.altLeft => 0xFFE9,
      LogicalKeyboardKey.altRight => 0xFFEA,
      LogicalKeyboardKey.metaLeft => 0xFFEB,
      LogicalKeyboardKey.metaRight => 0xFFEC,
      LogicalKeyboardKey.capsLock => 0xFFE5,
      LogicalKeyboardKey.numLock => 0xFF7F,
      LogicalKeyboardKey.scrollLock => 0xFF14,
      LogicalKeyboardKey.contextMenu => 0xFF67,
      LogicalKeyboardKey.numpadMultiply => 0xFFAA,
      LogicalKeyboardKey.numpadAdd => 0xFFAB,
      LogicalKeyboardKey.numpadSubtract => 0xFFAD,
      LogicalKeyboardKey.numpadDecimal => 0xFFAE,
      LogicalKeyboardKey.numpadDivide => 0xFFAF,
      LogicalKeyboardKey.numpad0 => 0xFFB0,
      LogicalKeyboardKey.numpad1 => 0xFFB1,
      LogicalKeyboardKey.numpad2 => 0xFFB2,
      LogicalKeyboardKey.numpad3 => 0xFFB3,
      LogicalKeyboardKey.numpad4 => 0xFFB4,
      LogicalKeyboardKey.numpad5 => 0xFFB5,
      LogicalKeyboardKey.numpad6 => 0xFFB6,
      LogicalKeyboardKey.numpad7 => 0xFFB7,
      LogicalKeyboardKey.numpad8 => 0xFFB8,
      LogicalKeyboardKey.numpad9 => 0xFFB9,
      LogicalKeyboardKey.f1 => 0xFFBE,
      LogicalKeyboardKey.f2 => 0xFFBF,
      LogicalKeyboardKey.f3 => 0xFFC0,
      LogicalKeyboardKey.f4 => 0xFFC1,
      LogicalKeyboardKey.f5 => 0xFFC2,
      LogicalKeyboardKey.f6 => 0xFFC3,
      LogicalKeyboardKey.f7 => 0xFFC4,
      LogicalKeyboardKey.f8 => 0xFFC5,
      LogicalKeyboardKey.f9 => 0xFFC6,
      LogicalKeyboardKey.f10 => 0xFFC7,
      LogicalKeyboardKey.f11 => 0xFFC8,
      LogicalKeyboardKey.f12 => 0xFFC9,
      _ => null,
    };

/// 将物理按键产生的可打印字符转换为 keysym：ASCII 使用标准 keysym，非 ASCII 使用 Unicode keysym。
int? keysymForCharacter(String? character) {
  if (character == null || character.isEmpty) return null;
  final runes = character.runes.toList(growable: false);
  if (runes.length != 1) return null;
  final codepoint = runes.single;
  if (codepoint < 0x20 || codepoint == 0x7F) return null;
  if (codepoint <= 0x7E) return codepoint;
  if (codepoint <= 0x10FFFF) return unicodeKeysymOffset + codepoint;
  return null;
}

/// 当按键事件没有可打印字符（如 Ctrl+C 等组合键）时，用逻辑键标签兜底映射 keysym。
int? keysymForLogicalKeyLabel(String label) {
  if (label.isEmpty) return null;
  final runes = label.runes.toList(growable: false);
  if (runes.length != 1) return null;
  final codepoint = runes.single;
  if (codepoint >= 0x41 && codepoint <= 0x5A) return codepoint + 0x20;
  return keysymForCharacter(label);
}

/// 将待发送文本逐字符转换为 keysym 序列。
///
/// RDP 下 ASCII 也走 Unicode keysym，避免大写/符号被当作未按 Shift 的扫描码；
/// VNC 下 ASCII 使用标准 X11 keysym，非 ASCII 使用 Unicode keysym。
Iterable<int> textToKeysyms(String text, {required bool unicodeAscii}) sync* {
  for (final rune in text.runes) {
    if (rune == 0x0A || rune == 0x0D) {
      yield 0xFF0D;
    } else if (rune == 0x09) {
      yield 0xFF09;
    } else if (rune == 0x7F) {
      yield 0xFF08;
    } else if (rune < 0x20) {
      continue;
    } else if (rune <= 0x7E && !unicodeAscii) {
      yield rune;
    } else if (rune <= 0x10FFFF) {
      yield unicodeKeysymOffset + rune;
    }
  }
}
