// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint, type=warning, deprecated_member_use, deprecated_member_use_from_same_package
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'pr_core.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$InputEvent {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is InputEvent);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'InputEvent()';
  }
}

/// @nodoc
class $InputEventCopyWith<$Res> {
  $InputEventCopyWith(InputEvent _, $Res Function(InputEvent) __);
}

/// Adds pattern-matching-related methods to [InputEvent].
extension InputEventPatterns on InputEvent {
  /// A variant of `map` that fallback to returning `orElse`.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case _:
  ///     return orElse();
  /// }
  /// ```

  @optionalTypeArgs
  TResult maybeMap<TResult extends Object?>({
    TResult Function(InputEvent_PointerMove value)? pointerMove,
    TResult Function(InputEvent_PointerButton value)? pointerButton,
    TResult Function(InputEvent_Scroll value)? scroll,
    TResult Function(InputEvent_Key value)? key,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case InputEvent_PointerMove() when pointerMove != null:
        return pointerMove(_that);
      case InputEvent_PointerButton() when pointerButton != null:
        return pointerButton(_that);
      case InputEvent_Scroll() when scroll != null:
        return scroll(_that);
      case InputEvent_Key() when key != null:
        return key(_that);
      case _:
        return orElse();
    }
  }

  /// A `switch`-like method, using callbacks.
  ///
  /// Callbacks receives the raw object, upcasted.
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case final Subclass2 value:
  ///     return ...;
  /// }
  /// ```

  @optionalTypeArgs
  TResult map<TResult extends Object?>({
    required TResult Function(InputEvent_PointerMove value) pointerMove,
    required TResult Function(InputEvent_PointerButton value) pointerButton,
    required TResult Function(InputEvent_Scroll value) scroll,
    required TResult Function(InputEvent_Key value) key,
  }) {
    final _that = this;
    switch (_that) {
      case InputEvent_PointerMove():
        return pointerMove(_that);
      case InputEvent_PointerButton():
        return pointerButton(_that);
      case InputEvent_Scroll():
        return scroll(_that);
      case InputEvent_Key():
        return key(_that);
    }
  }

  /// A variant of `map` that fallback to returning `null`.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case _:
  ///     return null;
  /// }
  /// ```

  @optionalTypeArgs
  TResult? mapOrNull<TResult extends Object?>({
    TResult? Function(InputEvent_PointerMove value)? pointerMove,
    TResult? Function(InputEvent_PointerButton value)? pointerButton,
    TResult? Function(InputEvent_Scroll value)? scroll,
    TResult? Function(InputEvent_Key value)? key,
  }) {
    final _that = this;
    switch (_that) {
      case InputEvent_PointerMove() when pointerMove != null:
        return pointerMove(_that);
      case InputEvent_PointerButton() when pointerButton != null:
        return pointerButton(_that);
      case InputEvent_Scroll() when scroll != null:
        return scroll(_that);
      case InputEvent_Key() when key != null:
        return key(_that);
      case _:
        return null;
    }
  }

  /// A variant of `when` that fallback to an `orElse` callback.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case _:
  ///     return orElse();
  /// }
  /// ```

  @optionalTypeArgs
  TResult maybeWhen<TResult extends Object?>({
    TResult Function(int x, int y)? pointerMove,
    TResult Function(int button, bool pressed, int x, int y)? pointerButton,
    TResult Function(int dx, int dy)? scroll,
    TResult Function(int keysym, int keycode, bool pressed)? key,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case InputEvent_PointerMove() when pointerMove != null:
        return pointerMove(_that.x, _that.y);
      case InputEvent_PointerButton() when pointerButton != null:
        return pointerButton(_that.button, _that.pressed, _that.x, _that.y);
      case InputEvent_Scroll() when scroll != null:
        return scroll(_that.dx, _that.dy);
      case InputEvent_Key() when key != null:
        return key(_that.keysym, _that.keycode, _that.pressed);
      case _:
        return orElse();
    }
  }

  /// A `switch`-like method, using callbacks.
  ///
  /// As opposed to `map`, this offers destructuring.
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case Subclass2(:final field2):
  ///     return ...;
  /// }
  /// ```

  @optionalTypeArgs
  TResult when<TResult extends Object?>({
    required TResult Function(int x, int y) pointerMove,
    required TResult Function(int button, bool pressed, int x, int y)
        pointerButton,
    required TResult Function(int dx, int dy) scroll,
    required TResult Function(int keysym, int keycode, bool pressed) key,
  }) {
    final _that = this;
    switch (_that) {
      case InputEvent_PointerMove():
        return pointerMove(_that.x, _that.y);
      case InputEvent_PointerButton():
        return pointerButton(_that.button, _that.pressed, _that.x, _that.y);
      case InputEvent_Scroll():
        return scroll(_that.dx, _that.dy);
      case InputEvent_Key():
        return key(_that.keysym, _that.keycode, _that.pressed);
    }
  }

  /// A variant of `when` that fallback to returning `null`
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case _:
  ///     return null;
  /// }
  /// ```

  @optionalTypeArgs
  TResult? whenOrNull<TResult extends Object?>({
    TResult? Function(int x, int y)? pointerMove,
    TResult? Function(int button, bool pressed, int x, int y)? pointerButton,
    TResult? Function(int dx, int dy)? scroll,
    TResult? Function(int keysym, int keycode, bool pressed)? key,
  }) {
    final _that = this;
    switch (_that) {
      case InputEvent_PointerMove() when pointerMove != null:
        return pointerMove(_that.x, _that.y);
      case InputEvent_PointerButton() when pointerButton != null:
        return pointerButton(_that.button, _that.pressed, _that.x, _that.y);
      case InputEvent_Scroll() when scroll != null:
        return scroll(_that.dx, _that.dy);
      case InputEvent_Key() when key != null:
        return key(_that.keysym, _that.keycode, _that.pressed);
      case _:
        return null;
    }
  }
}

/// @nodoc

class InputEvent_PointerMove extends InputEvent {
  const InputEvent_PointerMove({required this.x, required this.y}) : super._();

  final int x;
  final int y;

  /// Create a copy of InputEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $InputEvent_PointerMoveCopyWith<InputEvent_PointerMove> get copyWith =>
      _$InputEvent_PointerMoveCopyWithImpl<InputEvent_PointerMove>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is InputEvent_PointerMove &&
            (identical(other.x, x) || other.x == x) &&
            (identical(other.y, y) || other.y == y));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, x, y);
  }

  @override
  String toString() {
    return 'InputEvent.pointerMove(x: $x, y: $y)';
  }
}

/// @nodoc
abstract mixin class $InputEvent_PointerMoveCopyWith<$Res>
    implements $InputEventCopyWith<$Res> {
  factory $InputEvent_PointerMoveCopyWith(InputEvent_PointerMove value,
          $Res Function(InputEvent_PointerMove) _then) =
      _$InputEvent_PointerMoveCopyWithImpl;
  @useResult
  $Res call({int x, int y});
}

/// @nodoc
class _$InputEvent_PointerMoveCopyWithImpl<$Res>
    implements $InputEvent_PointerMoveCopyWith<$Res> {
  _$InputEvent_PointerMoveCopyWithImpl(this._self, this._then);

  final InputEvent_PointerMove _self;
  final $Res Function(InputEvent_PointerMove) _then;

  /// Create a copy of InputEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? x = null,
    Object? y = null,
  }) {
    return _then(InputEvent_PointerMove(
      x: null == x
          ? _self.x
          : x // ignore: cast_nullable_to_non_nullable
              as int,
      y: null == y
          ? _self.y
          : y // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class InputEvent_PointerButton extends InputEvent {
  const InputEvent_PointerButton(
      {required this.button,
      required this.pressed,
      required this.x,
      required this.y})
      : super._();

  final int button;
  final bool pressed;
  final int x;
  final int y;

  /// Create a copy of InputEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $InputEvent_PointerButtonCopyWith<InputEvent_PointerButton> get copyWith =>
      _$InputEvent_PointerButtonCopyWithImpl<InputEvent_PointerButton>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is InputEvent_PointerButton &&
            (identical(other.button, button) || other.button == button) &&
            (identical(other.pressed, pressed) || other.pressed == pressed) &&
            (identical(other.x, x) || other.x == x) &&
            (identical(other.y, y) || other.y == y));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, button, pressed, x, y);
  }

  @override
  String toString() {
    return 'InputEvent.pointerButton(button: $button, pressed: $pressed, x: $x, y: $y)';
  }
}

/// @nodoc
abstract mixin class $InputEvent_PointerButtonCopyWith<$Res>
    implements $InputEventCopyWith<$Res> {
  factory $InputEvent_PointerButtonCopyWith(InputEvent_PointerButton value,
          $Res Function(InputEvent_PointerButton) _then) =
      _$InputEvent_PointerButtonCopyWithImpl;
  @useResult
  $Res call({int button, bool pressed, int x, int y});
}

/// @nodoc
class _$InputEvent_PointerButtonCopyWithImpl<$Res>
    implements $InputEvent_PointerButtonCopyWith<$Res> {
  _$InputEvent_PointerButtonCopyWithImpl(this._self, this._then);

  final InputEvent_PointerButton _self;
  final $Res Function(InputEvent_PointerButton) _then;

  /// Create a copy of InputEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? button = null,
    Object? pressed = null,
    Object? x = null,
    Object? y = null,
  }) {
    return _then(InputEvent_PointerButton(
      button: null == button
          ? _self.button
          : button // ignore: cast_nullable_to_non_nullable
              as int,
      pressed: null == pressed
          ? _self.pressed
          : pressed // ignore: cast_nullable_to_non_nullable
              as bool,
      x: null == x
          ? _self.x
          : x // ignore: cast_nullable_to_non_nullable
              as int,
      y: null == y
          ? _self.y
          : y // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class InputEvent_Scroll extends InputEvent {
  const InputEvent_Scroll({required this.dx, required this.dy}) : super._();

  final int dx;
  final int dy;

  /// Create a copy of InputEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $InputEvent_ScrollCopyWith<InputEvent_Scroll> get copyWith =>
      _$InputEvent_ScrollCopyWithImpl<InputEvent_Scroll>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is InputEvent_Scroll &&
            (identical(other.dx, dx) || other.dx == dx) &&
            (identical(other.dy, dy) || other.dy == dy));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, dx, dy);
  }

  @override
  String toString() {
    return 'InputEvent.scroll(dx: $dx, dy: $dy)';
  }
}

/// @nodoc
abstract mixin class $InputEvent_ScrollCopyWith<$Res>
    implements $InputEventCopyWith<$Res> {
  factory $InputEvent_ScrollCopyWith(
          InputEvent_Scroll value, $Res Function(InputEvent_Scroll) _then) =
      _$InputEvent_ScrollCopyWithImpl;
  @useResult
  $Res call({int dx, int dy});
}

/// @nodoc
class _$InputEvent_ScrollCopyWithImpl<$Res>
    implements $InputEvent_ScrollCopyWith<$Res> {
  _$InputEvent_ScrollCopyWithImpl(this._self, this._then);

  final InputEvent_Scroll _self;
  final $Res Function(InputEvent_Scroll) _then;

  /// Create a copy of InputEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? dx = null,
    Object? dy = null,
  }) {
    return _then(InputEvent_Scroll(
      dx: null == dx
          ? _self.dx
          : dx // ignore: cast_nullable_to_non_nullable
              as int,
      dy: null == dy
          ? _self.dy
          : dy // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class InputEvent_Key extends InputEvent {
  const InputEvent_Key(
      {required this.keysym, required this.keycode, required this.pressed})
      : super._();

  final int keysym;
  final int keycode;
  final bool pressed;

  /// Create a copy of InputEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $InputEvent_KeyCopyWith<InputEvent_Key> get copyWith =>
      _$InputEvent_KeyCopyWithImpl<InputEvent_Key>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is InputEvent_Key &&
            (identical(other.keysym, keysym) || other.keysym == keysym) &&
            (identical(other.keycode, keycode) || other.keycode == keycode) &&
            (identical(other.pressed, pressed) || other.pressed == pressed));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, keysym, keycode, pressed);
  }

  @override
  String toString() {
    return 'InputEvent.key(keysym: $keysym, keycode: $keycode, pressed: $pressed)';
  }
}

/// @nodoc
abstract mixin class $InputEvent_KeyCopyWith<$Res>
    implements $InputEventCopyWith<$Res> {
  factory $InputEvent_KeyCopyWith(
          InputEvent_Key value, $Res Function(InputEvent_Key) _then) =
      _$InputEvent_KeyCopyWithImpl;
  @useResult
  $Res call({int keysym, int keycode, bool pressed});
}

/// @nodoc
class _$InputEvent_KeyCopyWithImpl<$Res>
    implements $InputEvent_KeyCopyWith<$Res> {
  _$InputEvent_KeyCopyWithImpl(this._self, this._then);

  final InputEvent_Key _self;
  final $Res Function(InputEvent_Key) _then;

  /// Create a copy of InputEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? keysym = null,
    Object? keycode = null,
    Object? pressed = null,
  }) {
    return _then(InputEvent_Key(
      keysym: null == keysym
          ? _self.keysym
          : keysym // ignore: cast_nullable_to_non_nullable
              as int,
      keycode: null == keycode
          ? _self.keycode
          : keycode // ignore: cast_nullable_to_non_nullable
              as int,
      pressed: null == pressed
          ? _self.pressed
          : pressed // ignore: cast_nullable_to_non_nullable
              as bool,
    ));
  }
}

/// @nodoc
mixin _$SessionEvent {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is SessionEvent);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'SessionEvent()';
  }
}

/// @nodoc
class $SessionEventCopyWith<$Res> {
  $SessionEventCopyWith(SessionEvent _, $Res Function(SessionEvent) __);
}

/// Adds pattern-matching-related methods to [SessionEvent].
extension SessionEventPatterns on SessionEvent {
  /// A variant of `map` that fallback to returning `orElse`.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case _:
  ///     return orElse();
  /// }
  /// ```

  @optionalTypeArgs
  TResult maybeMap<TResult extends Object?>({
    TResult Function(SessionEvent_Connecting value)? connecting,
    TResult Function(SessionEvent_Authenticating value)? authenticating,
    TResult Function(SessionEvent_Connected value)? connected,
    TResult Function(SessionEvent_Disconnected value)? disconnected,
    TResult Function(SessionEvent_ClipboardText value)? clipboardText,
    TResult Function(SessionEvent_HostCertificate value)? hostCertificate,
    TResult Function(SessionEvent_AudioPcm value)? audioPcm,
    TResult Function(SessionEvent_AudioVolume value)? audioVolume,
    TResult Function(SessionEvent_AudioPitch value)? audioPitch,
    TResult Function(SessionEvent_AudioClose value)? audioClose,
    TResult Function(SessionEvent_Frame value)? frame,
    TResult Function(SessionEvent_FramePatch value)? framePatch,
    TResult Function(SessionEvent_PointerDefault value)? pointerDefault,
    TResult Function(SessionEvent_PointerHidden value)? pointerHidden,
    TResult Function(SessionEvent_PointerPosition value)? pointerPosition,
    TResult Function(SessionEvent_PointerBitmap value)? pointerBitmap,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case SessionEvent_Connecting() when connecting != null:
        return connecting(_that);
      case SessionEvent_Authenticating() when authenticating != null:
        return authenticating(_that);
      case SessionEvent_Connected() when connected != null:
        return connected(_that);
      case SessionEvent_Disconnected() when disconnected != null:
        return disconnected(_that);
      case SessionEvent_ClipboardText() when clipboardText != null:
        return clipboardText(_that);
      case SessionEvent_HostCertificate() when hostCertificate != null:
        return hostCertificate(_that);
      case SessionEvent_AudioPcm() when audioPcm != null:
        return audioPcm(_that);
      case SessionEvent_AudioVolume() when audioVolume != null:
        return audioVolume(_that);
      case SessionEvent_AudioPitch() when audioPitch != null:
        return audioPitch(_that);
      case SessionEvent_AudioClose() when audioClose != null:
        return audioClose(_that);
      case SessionEvent_Frame() when frame != null:
        return frame(_that);
      case SessionEvent_FramePatch() when framePatch != null:
        return framePatch(_that);
      case SessionEvent_PointerDefault() when pointerDefault != null:
        return pointerDefault(_that);
      case SessionEvent_PointerHidden() when pointerHidden != null:
        return pointerHidden(_that);
      case SessionEvent_PointerPosition() when pointerPosition != null:
        return pointerPosition(_that);
      case SessionEvent_PointerBitmap() when pointerBitmap != null:
        return pointerBitmap(_that);
      case _:
        return orElse();
    }
  }

  /// A `switch`-like method, using callbacks.
  ///
  /// Callbacks receives the raw object, upcasted.
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case final Subclass2 value:
  ///     return ...;
  /// }
  /// ```

  @optionalTypeArgs
  TResult map<TResult extends Object?>({
    required TResult Function(SessionEvent_Connecting value) connecting,
    required TResult Function(SessionEvent_Authenticating value) authenticating,
    required TResult Function(SessionEvent_Connected value) connected,
    required TResult Function(SessionEvent_Disconnected value) disconnected,
    required TResult Function(SessionEvent_ClipboardText value) clipboardText,
    required TResult Function(SessionEvent_HostCertificate value)
        hostCertificate,
    required TResult Function(SessionEvent_AudioPcm value) audioPcm,
    required TResult Function(SessionEvent_AudioVolume value) audioVolume,
    required TResult Function(SessionEvent_AudioPitch value) audioPitch,
    required TResult Function(SessionEvent_AudioClose value) audioClose,
    required TResult Function(SessionEvent_Frame value) frame,
    required TResult Function(SessionEvent_FramePatch value) framePatch,
    required TResult Function(SessionEvent_PointerDefault value) pointerDefault,
    required TResult Function(SessionEvent_PointerHidden value) pointerHidden,
    required TResult Function(SessionEvent_PointerPosition value)
        pointerPosition,
    required TResult Function(SessionEvent_PointerBitmap value) pointerBitmap,
  }) {
    final _that = this;
    switch (_that) {
      case SessionEvent_Connecting():
        return connecting(_that);
      case SessionEvent_Authenticating():
        return authenticating(_that);
      case SessionEvent_Connected():
        return connected(_that);
      case SessionEvent_Disconnected():
        return disconnected(_that);
      case SessionEvent_ClipboardText():
        return clipboardText(_that);
      case SessionEvent_HostCertificate():
        return hostCertificate(_that);
      case SessionEvent_AudioPcm():
        return audioPcm(_that);
      case SessionEvent_AudioVolume():
        return audioVolume(_that);
      case SessionEvent_AudioPitch():
        return audioPitch(_that);
      case SessionEvent_AudioClose():
        return audioClose(_that);
      case SessionEvent_Frame():
        return frame(_that);
      case SessionEvent_FramePatch():
        return framePatch(_that);
      case SessionEvent_PointerDefault():
        return pointerDefault(_that);
      case SessionEvent_PointerHidden():
        return pointerHidden(_that);
      case SessionEvent_PointerPosition():
        return pointerPosition(_that);
      case SessionEvent_PointerBitmap():
        return pointerBitmap(_that);
    }
  }

  /// A variant of `map` that fallback to returning `null`.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case final Subclass value:
  ///     return ...;
  ///   case _:
  ///     return null;
  /// }
  /// ```

  @optionalTypeArgs
  TResult? mapOrNull<TResult extends Object?>({
    TResult? Function(SessionEvent_Connecting value)? connecting,
    TResult? Function(SessionEvent_Authenticating value)? authenticating,
    TResult? Function(SessionEvent_Connected value)? connected,
    TResult? Function(SessionEvent_Disconnected value)? disconnected,
    TResult? Function(SessionEvent_ClipboardText value)? clipboardText,
    TResult? Function(SessionEvent_HostCertificate value)? hostCertificate,
    TResult? Function(SessionEvent_AudioPcm value)? audioPcm,
    TResult? Function(SessionEvent_AudioVolume value)? audioVolume,
    TResult? Function(SessionEvent_AudioPitch value)? audioPitch,
    TResult? Function(SessionEvent_AudioClose value)? audioClose,
    TResult? Function(SessionEvent_Frame value)? frame,
    TResult? Function(SessionEvent_FramePatch value)? framePatch,
    TResult? Function(SessionEvent_PointerDefault value)? pointerDefault,
    TResult? Function(SessionEvent_PointerHidden value)? pointerHidden,
    TResult? Function(SessionEvent_PointerPosition value)? pointerPosition,
    TResult? Function(SessionEvent_PointerBitmap value)? pointerBitmap,
  }) {
    final _that = this;
    switch (_that) {
      case SessionEvent_Connecting() when connecting != null:
        return connecting(_that);
      case SessionEvent_Authenticating() when authenticating != null:
        return authenticating(_that);
      case SessionEvent_Connected() when connected != null:
        return connected(_that);
      case SessionEvent_Disconnected() when disconnected != null:
        return disconnected(_that);
      case SessionEvent_ClipboardText() when clipboardText != null:
        return clipboardText(_that);
      case SessionEvent_HostCertificate() when hostCertificate != null:
        return hostCertificate(_that);
      case SessionEvent_AudioPcm() when audioPcm != null:
        return audioPcm(_that);
      case SessionEvent_AudioVolume() when audioVolume != null:
        return audioVolume(_that);
      case SessionEvent_AudioPitch() when audioPitch != null:
        return audioPitch(_that);
      case SessionEvent_AudioClose() when audioClose != null:
        return audioClose(_that);
      case SessionEvent_Frame() when frame != null:
        return frame(_that);
      case SessionEvent_FramePatch() when framePatch != null:
        return framePatch(_that);
      case SessionEvent_PointerDefault() when pointerDefault != null:
        return pointerDefault(_that);
      case SessionEvent_PointerHidden() when pointerHidden != null:
        return pointerHidden(_that);
      case SessionEvent_PointerPosition() when pointerPosition != null:
        return pointerPosition(_that);
      case SessionEvent_PointerBitmap() when pointerBitmap != null:
        return pointerBitmap(_that);
      case _:
        return null;
    }
  }

  /// A variant of `when` that fallback to an `orElse` callback.
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case _:
  ///     return orElse();
  /// }
  /// ```

  @optionalTypeArgs
  TResult maybeWhen<TResult extends Object?>({
    TResult Function()? connecting,
    TResult Function()? authenticating,
    TResult Function(int width, int height)? connected,
    TResult Function(String reason)? disconnected,
    TResult Function(String field0)? clipboardText,
    TResult Function(Uint8List certificateDer, String fingerprintSha256)?
        hostCertificate,
    TResult Function(
            int sampleRate, int channels, int timestamp, Int16List pcm)?
        audioPcm,
    TResult Function(int left, int right)? audioVolume,
    TResult Function(int pitch)? audioPitch,
    TResult Function()? audioClose,
    TResult Function(int width, int height, Uint8List rgba)? frame,
    TResult Function(int x, int y, int width, int height, Uint8List rgba)?
        framePatch,
    TResult Function()? pointerDefault,
    TResult Function()? pointerHidden,
    TResult Function(int x, int y)? pointerPosition,
    TResult Function(
            int width, int height, int hotspotX, int hotspotY, Uint8List rgba)?
        pointerBitmap,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case SessionEvent_Connecting() when connecting != null:
        return connecting();
      case SessionEvent_Authenticating() when authenticating != null:
        return authenticating();
      case SessionEvent_Connected() when connected != null:
        return connected(_that.width, _that.height);
      case SessionEvent_Disconnected() when disconnected != null:
        return disconnected(_that.reason);
      case SessionEvent_ClipboardText() when clipboardText != null:
        return clipboardText(_that.field0);
      case SessionEvent_HostCertificate() when hostCertificate != null:
        return hostCertificate(_that.certificateDer, _that.fingerprintSha256);
      case SessionEvent_AudioPcm() when audioPcm != null:
        return audioPcm(
            _that.sampleRate, _that.channels, _that.timestamp, _that.pcm);
      case SessionEvent_AudioVolume() when audioVolume != null:
        return audioVolume(_that.left, _that.right);
      case SessionEvent_AudioPitch() when audioPitch != null:
        return audioPitch(_that.pitch);
      case SessionEvent_AudioClose() when audioClose != null:
        return audioClose();
      case SessionEvent_Frame() when frame != null:
        return frame(_that.width, _that.height, _that.rgba);
      case SessionEvent_FramePatch() when framePatch != null:
        return framePatch(
            _that.x, _that.y, _that.width, _that.height, _that.rgba);
      case SessionEvent_PointerDefault() when pointerDefault != null:
        return pointerDefault();
      case SessionEvent_PointerHidden() when pointerHidden != null:
        return pointerHidden();
      case SessionEvent_PointerPosition() when pointerPosition != null:
        return pointerPosition(_that.x, _that.y);
      case SessionEvent_PointerBitmap() when pointerBitmap != null:
        return pointerBitmap(_that.width, _that.height, _that.hotspotX,
            _that.hotspotY, _that.rgba);
      case _:
        return orElse();
    }
  }

  /// A `switch`-like method, using callbacks.
  ///
  /// As opposed to `map`, this offers destructuring.
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case Subclass2(:final field2):
  ///     return ...;
  /// }
  /// ```

  @optionalTypeArgs
  TResult when<TResult extends Object?>({
    required TResult Function() connecting,
    required TResult Function() authenticating,
    required TResult Function(int width, int height) connected,
    required TResult Function(String reason) disconnected,
    required TResult Function(String field0) clipboardText,
    required TResult Function(
            Uint8List certificateDer, String fingerprintSha256)
        hostCertificate,
    required TResult Function(
            int sampleRate, int channels, int timestamp, Int16List pcm)
        audioPcm,
    required TResult Function(int left, int right) audioVolume,
    required TResult Function(int pitch) audioPitch,
    required TResult Function() audioClose,
    required TResult Function(int width, int height, Uint8List rgba) frame,
    required TResult Function(
            int x, int y, int width, int height, Uint8List rgba)
        framePatch,
    required TResult Function() pointerDefault,
    required TResult Function() pointerHidden,
    required TResult Function(int x, int y) pointerPosition,
    required TResult Function(
            int width, int height, int hotspotX, int hotspotY, Uint8List rgba)
        pointerBitmap,
  }) {
    final _that = this;
    switch (_that) {
      case SessionEvent_Connecting():
        return connecting();
      case SessionEvent_Authenticating():
        return authenticating();
      case SessionEvent_Connected():
        return connected(_that.width, _that.height);
      case SessionEvent_Disconnected():
        return disconnected(_that.reason);
      case SessionEvent_ClipboardText():
        return clipboardText(_that.field0);
      case SessionEvent_HostCertificate():
        return hostCertificate(_that.certificateDer, _that.fingerprintSha256);
      case SessionEvent_AudioPcm():
        return audioPcm(
            _that.sampleRate, _that.channels, _that.timestamp, _that.pcm);
      case SessionEvent_AudioVolume():
        return audioVolume(_that.left, _that.right);
      case SessionEvent_AudioPitch():
        return audioPitch(_that.pitch);
      case SessionEvent_AudioClose():
        return audioClose();
      case SessionEvent_Frame():
        return frame(_that.width, _that.height, _that.rgba);
      case SessionEvent_FramePatch():
        return framePatch(
            _that.x, _that.y, _that.width, _that.height, _that.rgba);
      case SessionEvent_PointerDefault():
        return pointerDefault();
      case SessionEvent_PointerHidden():
        return pointerHidden();
      case SessionEvent_PointerPosition():
        return pointerPosition(_that.x, _that.y);
      case SessionEvent_PointerBitmap():
        return pointerBitmap(_that.width, _that.height, _that.hotspotX,
            _that.hotspotY, _that.rgba);
    }
  }

  /// A variant of `when` that fallback to returning `null`
  ///
  /// It is equivalent to doing:
  /// ```dart
  /// switch (sealedClass) {
  ///   case Subclass(:final field):
  ///     return ...;
  ///   case _:
  ///     return null;
  /// }
  /// ```

  @optionalTypeArgs
  TResult? whenOrNull<TResult extends Object?>({
    TResult? Function()? connecting,
    TResult? Function()? authenticating,
    TResult? Function(int width, int height)? connected,
    TResult? Function(String reason)? disconnected,
    TResult? Function(String field0)? clipboardText,
    TResult? Function(Uint8List certificateDer, String fingerprintSha256)?
        hostCertificate,
    TResult? Function(
            int sampleRate, int channels, int timestamp, Int16List pcm)?
        audioPcm,
    TResult? Function(int left, int right)? audioVolume,
    TResult? Function(int pitch)? audioPitch,
    TResult? Function()? audioClose,
    TResult? Function(int width, int height, Uint8List rgba)? frame,
    TResult? Function(int x, int y, int width, int height, Uint8List rgba)?
        framePatch,
    TResult? Function()? pointerDefault,
    TResult? Function()? pointerHidden,
    TResult? Function(int x, int y)? pointerPosition,
    TResult? Function(
            int width, int height, int hotspotX, int hotspotY, Uint8List rgba)?
        pointerBitmap,
  }) {
    final _that = this;
    switch (_that) {
      case SessionEvent_Connecting() when connecting != null:
        return connecting();
      case SessionEvent_Authenticating() when authenticating != null:
        return authenticating();
      case SessionEvent_Connected() when connected != null:
        return connected(_that.width, _that.height);
      case SessionEvent_Disconnected() when disconnected != null:
        return disconnected(_that.reason);
      case SessionEvent_ClipboardText() when clipboardText != null:
        return clipboardText(_that.field0);
      case SessionEvent_HostCertificate() when hostCertificate != null:
        return hostCertificate(_that.certificateDer, _that.fingerprintSha256);
      case SessionEvent_AudioPcm() when audioPcm != null:
        return audioPcm(
            _that.sampleRate, _that.channels, _that.timestamp, _that.pcm);
      case SessionEvent_AudioVolume() when audioVolume != null:
        return audioVolume(_that.left, _that.right);
      case SessionEvent_AudioPitch() when audioPitch != null:
        return audioPitch(_that.pitch);
      case SessionEvent_AudioClose() when audioClose != null:
        return audioClose();
      case SessionEvent_Frame() when frame != null:
        return frame(_that.width, _that.height, _that.rgba);
      case SessionEvent_FramePatch() when framePatch != null:
        return framePatch(
            _that.x, _that.y, _that.width, _that.height, _that.rgba);
      case SessionEvent_PointerDefault() when pointerDefault != null:
        return pointerDefault();
      case SessionEvent_PointerHidden() when pointerHidden != null:
        return pointerHidden();
      case SessionEvent_PointerPosition() when pointerPosition != null:
        return pointerPosition(_that.x, _that.y);
      case SessionEvent_PointerBitmap() when pointerBitmap != null:
        return pointerBitmap(_that.width, _that.height, _that.hotspotX,
            _that.hotspotY, _that.rgba);
      case _:
        return null;
    }
  }
}

/// @nodoc

class SessionEvent_Connecting extends SessionEvent {
  const SessionEvent_Connecting() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is SessionEvent_Connecting);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'SessionEvent.connecting()';
  }
}

/// @nodoc

class SessionEvent_Authenticating extends SessionEvent {
  const SessionEvent_Authenticating() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_Authenticating);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'SessionEvent.authenticating()';
  }
}

/// @nodoc

class SessionEvent_Connected extends SessionEvent {
  const SessionEvent_Connected({required this.width, required this.height})
      : super._();

  final int width;
  final int height;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_ConnectedCopyWith<SessionEvent_Connected> get copyWith =>
      _$SessionEvent_ConnectedCopyWithImpl<SessionEvent_Connected>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_Connected &&
            (identical(other.width, width) || other.width == width) &&
            (identical(other.height, height) || other.height == height));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, width, height);
  }

  @override
  String toString() {
    return 'SessionEvent.connected(width: $width, height: $height)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_ConnectedCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_ConnectedCopyWith(SessionEvent_Connected value,
          $Res Function(SessionEvent_Connected) _then) =
      _$SessionEvent_ConnectedCopyWithImpl;
  @useResult
  $Res call({int width, int height});
}

/// @nodoc
class _$SessionEvent_ConnectedCopyWithImpl<$Res>
    implements $SessionEvent_ConnectedCopyWith<$Res> {
  _$SessionEvent_ConnectedCopyWithImpl(this._self, this._then);

  final SessionEvent_Connected _self;
  final $Res Function(SessionEvent_Connected) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? width = null,
    Object? height = null,
  }) {
    return _then(SessionEvent_Connected(
      width: null == width
          ? _self.width
          : width // ignore: cast_nullable_to_non_nullable
              as int,
      height: null == height
          ? _self.height
          : height // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class SessionEvent_Disconnected extends SessionEvent {
  const SessionEvent_Disconnected({required this.reason}) : super._();

  final String reason;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_DisconnectedCopyWith<SessionEvent_Disconnected> get copyWith =>
      _$SessionEvent_DisconnectedCopyWithImpl<SessionEvent_Disconnected>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_Disconnected &&
            (identical(other.reason, reason) || other.reason == reason));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, reason);
  }

  @override
  String toString() {
    return 'SessionEvent.disconnected(reason: $reason)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_DisconnectedCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_DisconnectedCopyWith(SessionEvent_Disconnected value,
          $Res Function(SessionEvent_Disconnected) _then) =
      _$SessionEvent_DisconnectedCopyWithImpl;
  @useResult
  $Res call({String reason});
}

/// @nodoc
class _$SessionEvent_DisconnectedCopyWithImpl<$Res>
    implements $SessionEvent_DisconnectedCopyWith<$Res> {
  _$SessionEvent_DisconnectedCopyWithImpl(this._self, this._then);

  final SessionEvent_Disconnected _self;
  final $Res Function(SessionEvent_Disconnected) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? reason = null,
  }) {
    return _then(SessionEvent_Disconnected(
      reason: null == reason
          ? _self.reason
          : reason // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class SessionEvent_ClipboardText extends SessionEvent {
  const SessionEvent_ClipboardText(this.field0) : super._();

  final String field0;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_ClipboardTextCopyWith<SessionEvent_ClipboardText>
      get copyWith =>
          _$SessionEvent_ClipboardTextCopyWithImpl<SessionEvent_ClipboardText>(
              this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_ClipboardText &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, field0);
  }

  @override
  String toString() {
    return 'SessionEvent.clipboardText(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_ClipboardTextCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_ClipboardTextCopyWith(SessionEvent_ClipboardText value,
          $Res Function(SessionEvent_ClipboardText) _then) =
      _$SessionEvent_ClipboardTextCopyWithImpl;
  @useResult
  $Res call({String field0});
}

/// @nodoc
class _$SessionEvent_ClipboardTextCopyWithImpl<$Res>
    implements $SessionEvent_ClipboardTextCopyWith<$Res> {
  _$SessionEvent_ClipboardTextCopyWithImpl(this._self, this._then);

  final SessionEvent_ClipboardText _self;
  final $Res Function(SessionEvent_ClipboardText) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(SessionEvent_ClipboardText(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class SessionEvent_HostCertificate extends SessionEvent {
  const SessionEvent_HostCertificate(
      {required this.certificateDer, required this.fingerprintSha256})
      : super._();

  final Uint8List certificateDer;
  final String fingerprintSha256;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_HostCertificateCopyWith<SessionEvent_HostCertificate>
      get copyWith => _$SessionEvent_HostCertificateCopyWithImpl<
          SessionEvent_HostCertificate>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_HostCertificate &&
            const DeepCollectionEquality()
                .equals(other.certificateDer, certificateDer) &&
            (identical(other.fingerprintSha256, fingerprintSha256) ||
                other.fingerprintSha256 == fingerprintSha256));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType,
        const DeepCollectionEquality().hash(certificateDer), fingerprintSha256);
  }

  @override
  String toString() {
    return 'SessionEvent.hostCertificate(certificateDer: $certificateDer, fingerprintSha256: $fingerprintSha256)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_HostCertificateCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_HostCertificateCopyWith(
          SessionEvent_HostCertificate value,
          $Res Function(SessionEvent_HostCertificate) _then) =
      _$SessionEvent_HostCertificateCopyWithImpl;
  @useResult
  $Res call({Uint8List certificateDer, String fingerprintSha256});
}

/// @nodoc
class _$SessionEvent_HostCertificateCopyWithImpl<$Res>
    implements $SessionEvent_HostCertificateCopyWith<$Res> {
  _$SessionEvent_HostCertificateCopyWithImpl(this._self, this._then);

  final SessionEvent_HostCertificate _self;
  final $Res Function(SessionEvent_HostCertificate) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? certificateDer = null,
    Object? fingerprintSha256 = null,
  }) {
    return _then(SessionEvent_HostCertificate(
      certificateDer: null == certificateDer
          ? _self.certificateDer
          : certificateDer // ignore: cast_nullable_to_non_nullable
              as Uint8List,
      fingerprintSha256: null == fingerprintSha256
          ? _self.fingerprintSha256
          : fingerprintSha256 // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class SessionEvent_AudioPcm extends SessionEvent {
  const SessionEvent_AudioPcm(
      {required this.sampleRate,
      required this.channels,
      required this.timestamp,
      required this.pcm})
      : super._();

  final int sampleRate;
  final int channels;
  final int timestamp;
  final Int16List pcm;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_AudioPcmCopyWith<SessionEvent_AudioPcm> get copyWith =>
      _$SessionEvent_AudioPcmCopyWithImpl<SessionEvent_AudioPcm>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_AudioPcm &&
            (identical(other.sampleRate, sampleRate) ||
                other.sampleRate == sampleRate) &&
            (identical(other.channels, channels) ||
                other.channels == channels) &&
            (identical(other.timestamp, timestamp) ||
                other.timestamp == timestamp) &&
            const DeepCollectionEquality().equals(other.pcm, pcm));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, sampleRate, channels, timestamp,
        const DeepCollectionEquality().hash(pcm));
  }

  @override
  String toString() {
    return 'SessionEvent.audioPcm(sampleRate: $sampleRate, channels: $channels, timestamp: $timestamp, pcm: $pcm)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_AudioPcmCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_AudioPcmCopyWith(SessionEvent_AudioPcm value,
          $Res Function(SessionEvent_AudioPcm) _then) =
      _$SessionEvent_AudioPcmCopyWithImpl;
  @useResult
  $Res call({int sampleRate, int channels, int timestamp, Int16List pcm});
}

/// @nodoc
class _$SessionEvent_AudioPcmCopyWithImpl<$Res>
    implements $SessionEvent_AudioPcmCopyWith<$Res> {
  _$SessionEvent_AudioPcmCopyWithImpl(this._self, this._then);

  final SessionEvent_AudioPcm _self;
  final $Res Function(SessionEvent_AudioPcm) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? sampleRate = null,
    Object? channels = null,
    Object? timestamp = null,
    Object? pcm = null,
  }) {
    return _then(SessionEvent_AudioPcm(
      sampleRate: null == sampleRate
          ? _self.sampleRate
          : sampleRate // ignore: cast_nullable_to_non_nullable
              as int,
      channels: null == channels
          ? _self.channels
          : channels // ignore: cast_nullable_to_non_nullable
              as int,
      timestamp: null == timestamp
          ? _self.timestamp
          : timestamp // ignore: cast_nullable_to_non_nullable
              as int,
      pcm: null == pcm
          ? _self.pcm
          : pcm // ignore: cast_nullable_to_non_nullable
              as Int16List,
    ));
  }
}

/// @nodoc

class SessionEvent_AudioVolume extends SessionEvent {
  const SessionEvent_AudioVolume({required this.left, required this.right})
      : super._();

  final int left;
  final int right;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_AudioVolumeCopyWith<SessionEvent_AudioVolume> get copyWith =>
      _$SessionEvent_AudioVolumeCopyWithImpl<SessionEvent_AudioVolume>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_AudioVolume &&
            (identical(other.left, left) || other.left == left) &&
            (identical(other.right, right) || other.right == right));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, left, right);
  }

  @override
  String toString() {
    return 'SessionEvent.audioVolume(left: $left, right: $right)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_AudioVolumeCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_AudioVolumeCopyWith(SessionEvent_AudioVolume value,
          $Res Function(SessionEvent_AudioVolume) _then) =
      _$SessionEvent_AudioVolumeCopyWithImpl;
  @useResult
  $Res call({int left, int right});
}

/// @nodoc
class _$SessionEvent_AudioVolumeCopyWithImpl<$Res>
    implements $SessionEvent_AudioVolumeCopyWith<$Res> {
  _$SessionEvent_AudioVolumeCopyWithImpl(this._self, this._then);

  final SessionEvent_AudioVolume _self;
  final $Res Function(SessionEvent_AudioVolume) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? left = null,
    Object? right = null,
  }) {
    return _then(SessionEvent_AudioVolume(
      left: null == left
          ? _self.left
          : left // ignore: cast_nullable_to_non_nullable
              as int,
      right: null == right
          ? _self.right
          : right // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class SessionEvent_AudioPitch extends SessionEvent {
  const SessionEvent_AudioPitch({required this.pitch}) : super._();

  final int pitch;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_AudioPitchCopyWith<SessionEvent_AudioPitch> get copyWith =>
      _$SessionEvent_AudioPitchCopyWithImpl<SessionEvent_AudioPitch>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_AudioPitch &&
            (identical(other.pitch, pitch) || other.pitch == pitch));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, pitch);
  }

  @override
  String toString() {
    return 'SessionEvent.audioPitch(pitch: $pitch)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_AudioPitchCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_AudioPitchCopyWith(SessionEvent_AudioPitch value,
          $Res Function(SessionEvent_AudioPitch) _then) =
      _$SessionEvent_AudioPitchCopyWithImpl;
  @useResult
  $Res call({int pitch});
}

/// @nodoc
class _$SessionEvent_AudioPitchCopyWithImpl<$Res>
    implements $SessionEvent_AudioPitchCopyWith<$Res> {
  _$SessionEvent_AudioPitchCopyWithImpl(this._self, this._then);

  final SessionEvent_AudioPitch _self;
  final $Res Function(SessionEvent_AudioPitch) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? pitch = null,
  }) {
    return _then(SessionEvent_AudioPitch(
      pitch: null == pitch
          ? _self.pitch
          : pitch // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class SessionEvent_AudioClose extends SessionEvent {
  const SessionEvent_AudioClose() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is SessionEvent_AudioClose);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'SessionEvent.audioClose()';
  }
}

/// @nodoc

class SessionEvent_Frame extends SessionEvent {
  const SessionEvent_Frame(
      {required this.width, required this.height, required this.rgba})
      : super._();

  final int width;
  final int height;
  final Uint8List rgba;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_FrameCopyWith<SessionEvent_Frame> get copyWith =>
      _$SessionEvent_FrameCopyWithImpl<SessionEvent_Frame>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_Frame &&
            (identical(other.width, width) || other.width == width) &&
            (identical(other.height, height) || other.height == height) &&
            const DeepCollectionEquality().equals(other.rgba, rgba));
  }

  @override
  int get hashCode {
    return Object.hash(
        runtimeType, width, height, const DeepCollectionEquality().hash(rgba));
  }

  @override
  String toString() {
    return 'SessionEvent.frame(width: $width, height: $height, rgba: $rgba)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_FrameCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_FrameCopyWith(
          SessionEvent_Frame value, $Res Function(SessionEvent_Frame) _then) =
      _$SessionEvent_FrameCopyWithImpl;
  @useResult
  $Res call({int width, int height, Uint8List rgba});
}

/// @nodoc
class _$SessionEvent_FrameCopyWithImpl<$Res>
    implements $SessionEvent_FrameCopyWith<$Res> {
  _$SessionEvent_FrameCopyWithImpl(this._self, this._then);

  final SessionEvent_Frame _self;
  final $Res Function(SessionEvent_Frame) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? width = null,
    Object? height = null,
    Object? rgba = null,
  }) {
    return _then(SessionEvent_Frame(
      width: null == width
          ? _self.width
          : width // ignore: cast_nullable_to_non_nullable
              as int,
      height: null == height
          ? _self.height
          : height // ignore: cast_nullable_to_non_nullable
              as int,
      rgba: null == rgba
          ? _self.rgba
          : rgba // ignore: cast_nullable_to_non_nullable
              as Uint8List,
    ));
  }
}

/// @nodoc

class SessionEvent_FramePatch extends SessionEvent {
  const SessionEvent_FramePatch(
      {required this.x,
      required this.y,
      required this.width,
      required this.height,
      required this.rgba})
      : super._();

  final int x;
  final int y;
  final int width;
  final int height;
  final Uint8List rgba;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_FramePatchCopyWith<SessionEvent_FramePatch> get copyWith =>
      _$SessionEvent_FramePatchCopyWithImpl<SessionEvent_FramePatch>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_FramePatch &&
            (identical(other.x, x) || other.x == x) &&
            (identical(other.y, y) || other.y == y) &&
            (identical(other.width, width) || other.width == width) &&
            (identical(other.height, height) || other.height == height) &&
            const DeepCollectionEquality().equals(other.rgba, rgba));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, x, y, width, height,
        const DeepCollectionEquality().hash(rgba));
  }

  @override
  String toString() {
    return 'SessionEvent.framePatch(x: $x, y: $y, width: $width, height: $height, rgba: $rgba)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_FramePatchCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_FramePatchCopyWith(SessionEvent_FramePatch value,
          $Res Function(SessionEvent_FramePatch) _then) =
      _$SessionEvent_FramePatchCopyWithImpl;
  @useResult
  $Res call({int x, int y, int width, int height, Uint8List rgba});
}

/// @nodoc
class _$SessionEvent_FramePatchCopyWithImpl<$Res>
    implements $SessionEvent_FramePatchCopyWith<$Res> {
  _$SessionEvent_FramePatchCopyWithImpl(this._self, this._then);

  final SessionEvent_FramePatch _self;
  final $Res Function(SessionEvent_FramePatch) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? x = null,
    Object? y = null,
    Object? width = null,
    Object? height = null,
    Object? rgba = null,
  }) {
    return _then(SessionEvent_FramePatch(
      x: null == x
          ? _self.x
          : x // ignore: cast_nullable_to_non_nullable
              as int,
      y: null == y
          ? _self.y
          : y // ignore: cast_nullable_to_non_nullable
              as int,
      width: null == width
          ? _self.width
          : width // ignore: cast_nullable_to_non_nullable
              as int,
      height: null == height
          ? _self.height
          : height // ignore: cast_nullable_to_non_nullable
              as int,
      rgba: null == rgba
          ? _self.rgba
          : rgba // ignore: cast_nullable_to_non_nullable
              as Uint8List,
    ));
  }
}

/// @nodoc

class SessionEvent_PointerDefault extends SessionEvent {
  const SessionEvent_PointerDefault() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_PointerDefault);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'SessionEvent.pointerDefault()';
  }
}

/// @nodoc

class SessionEvent_PointerHidden extends SessionEvent {
  const SessionEvent_PointerHidden() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_PointerHidden);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'SessionEvent.pointerHidden()';
  }
}

/// @nodoc

class SessionEvent_PointerPosition extends SessionEvent {
  const SessionEvent_PointerPosition({required this.x, required this.y})
      : super._();

  final int x;
  final int y;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_PointerPositionCopyWith<SessionEvent_PointerPosition>
      get copyWith => _$SessionEvent_PointerPositionCopyWithImpl<
          SessionEvent_PointerPosition>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_PointerPosition &&
            (identical(other.x, x) || other.x == x) &&
            (identical(other.y, y) || other.y == y));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, x, y);
  }

  @override
  String toString() {
    return 'SessionEvent.pointerPosition(x: $x, y: $y)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_PointerPositionCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_PointerPositionCopyWith(
          SessionEvent_PointerPosition value,
          $Res Function(SessionEvent_PointerPosition) _then) =
      _$SessionEvent_PointerPositionCopyWithImpl;
  @useResult
  $Res call({int x, int y});
}

/// @nodoc
class _$SessionEvent_PointerPositionCopyWithImpl<$Res>
    implements $SessionEvent_PointerPositionCopyWith<$Res> {
  _$SessionEvent_PointerPositionCopyWithImpl(this._self, this._then);

  final SessionEvent_PointerPosition _self;
  final $Res Function(SessionEvent_PointerPosition) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? x = null,
    Object? y = null,
  }) {
    return _then(SessionEvent_PointerPosition(
      x: null == x
          ? _self.x
          : x // ignore: cast_nullable_to_non_nullable
              as int,
      y: null == y
          ? _self.y
          : y // ignore: cast_nullable_to_non_nullable
              as int,
    ));
  }
}

/// @nodoc

class SessionEvent_PointerBitmap extends SessionEvent {
  const SessionEvent_PointerBitmap(
      {required this.width,
      required this.height,
      required this.hotspotX,
      required this.hotspotY,
      required this.rgba})
      : super._();

  final int width;
  final int height;
  final int hotspotX;
  final int hotspotY;
  final Uint8List rgba;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $SessionEvent_PointerBitmapCopyWith<SessionEvent_PointerBitmap>
      get copyWith =>
          _$SessionEvent_PointerBitmapCopyWithImpl<SessionEvent_PointerBitmap>(
              this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is SessionEvent_PointerBitmap &&
            (identical(other.width, width) || other.width == width) &&
            (identical(other.height, height) || other.height == height) &&
            (identical(other.hotspotX, hotspotX) ||
                other.hotspotX == hotspotX) &&
            (identical(other.hotspotY, hotspotY) ||
                other.hotspotY == hotspotY) &&
            const DeepCollectionEquality().equals(other.rgba, rgba));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, width, height, hotspotX, hotspotY,
        const DeepCollectionEquality().hash(rgba));
  }

  @override
  String toString() {
    return 'SessionEvent.pointerBitmap(width: $width, height: $height, hotspotX: $hotspotX, hotspotY: $hotspotY, rgba: $rgba)';
  }
}

/// @nodoc
abstract mixin class $SessionEvent_PointerBitmapCopyWith<$Res>
    implements $SessionEventCopyWith<$Res> {
  factory $SessionEvent_PointerBitmapCopyWith(SessionEvent_PointerBitmap value,
          $Res Function(SessionEvent_PointerBitmap) _then) =
      _$SessionEvent_PointerBitmapCopyWithImpl;
  @useResult
  $Res call(
      {int width, int height, int hotspotX, int hotspotY, Uint8List rgba});
}

/// @nodoc
class _$SessionEvent_PointerBitmapCopyWithImpl<$Res>
    implements $SessionEvent_PointerBitmapCopyWith<$Res> {
  _$SessionEvent_PointerBitmapCopyWithImpl(this._self, this._then);

  final SessionEvent_PointerBitmap _self;
  final $Res Function(SessionEvent_PointerBitmap) _then;

  /// Create a copy of SessionEvent
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? width = null,
    Object? height = null,
    Object? hotspotX = null,
    Object? hotspotY = null,
    Object? rgba = null,
  }) {
    return _then(SessionEvent_PointerBitmap(
      width: null == width
          ? _self.width
          : width // ignore: cast_nullable_to_non_nullable
              as int,
      height: null == height
          ? _self.height
          : height // ignore: cast_nullable_to_non_nullable
              as int,
      hotspotX: null == hotspotX
          ? _self.hotspotX
          : hotspotX // ignore: cast_nullable_to_non_nullable
              as int,
      hotspotY: null == hotspotY
          ? _self.hotspotY
          : hotspotY // ignore: cast_nullable_to_non_nullable
              as int,
      rgba: null == rgba
          ? _self.rgba
          : rgba // ignore: cast_nullable_to_non_nullable
              as Uint8List,
    ));
  }
}

// dart format on
