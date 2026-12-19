// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint, type=warning, deprecated_member_use, deprecated_member_use_from_same_package
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'ffi_error.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$FfiError {
  String get field0;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $FfiErrorCopyWith<FfiError> get copyWith =>
      _$FfiErrorCopyWithImpl<FfiError>(this as FfiError, _$identity);

  @override
  bool operator ==(Object other) {
    final _this = this as FfiError;
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is FfiError &&
            (identical(other.field0, _this.field0) ||
                other.field0 == _this.field0));
  }

  @override
  int get hashCode {
    final _this = this as FfiError;
    return Object.hash(runtimeType, _this.field0);
  }

  @override
  String toString() {
    final _this = this as FfiError;
    return 'FfiError(field0: ${_this.field0})';
  }
}

/// @nodoc
abstract mixin class $FfiErrorCopyWith<$Res> {
  factory $FfiErrorCopyWith(FfiError value, $Res Function(FfiError) _then) =
      _$FfiErrorCopyWithImpl;
  @useResult
  $Res call({String field0});
}

/// @nodoc
class _$FfiErrorCopyWithImpl<$Res> implements $FfiErrorCopyWith<$Res> {
  _$FfiErrorCopyWithImpl(this._self, this._then);

  final FfiError _self;
  final $Res Function(FfiError) _then;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  @override
  $Res call({
    Object? field0 = null,
  }) {
    return _then(_self.copyWith(
      field0: null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// Adds pattern-matching-related methods to [FfiError].
extension FfiErrorPatterns on FfiError {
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
    TResult Function(FfiError_Protocol value)? protocol,
    TResult Function(FfiError_Io value)? io,
    TResult Function(FfiError_Auth value)? auth,
    TResult Function(FfiError_Unimplemented value)? unimplemented,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case FfiError_Protocol() when protocol != null:
        return protocol(_that);
      case FfiError_Io() when io != null:
        return io(_that);
      case FfiError_Auth() when auth != null:
        return auth(_that);
      case FfiError_Unimplemented() when unimplemented != null:
        return unimplemented(_that);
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
    required TResult Function(FfiError_Protocol value) protocol,
    required TResult Function(FfiError_Io value) io,
    required TResult Function(FfiError_Auth value) auth,
    required TResult Function(FfiError_Unimplemented value) unimplemented,
  }) {
    final _that = this;
    switch (_that) {
      case FfiError_Protocol():
        return protocol(_that);
      case FfiError_Io():
        return io(_that);
      case FfiError_Auth():
        return auth(_that);
      case FfiError_Unimplemented():
        return unimplemented(_that);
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
    TResult? Function(FfiError_Protocol value)? protocol,
    TResult? Function(FfiError_Io value)? io,
    TResult? Function(FfiError_Auth value)? auth,
    TResult? Function(FfiError_Unimplemented value)? unimplemented,
  }) {
    final _that = this;
    switch (_that) {
      case FfiError_Protocol() when protocol != null:
        return protocol(_that);
      case FfiError_Io() when io != null:
        return io(_that);
      case FfiError_Auth() when auth != null:
        return auth(_that);
      case FfiError_Unimplemented() when unimplemented != null:
        return unimplemented(_that);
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
    TResult Function(String field0)? protocol,
    TResult Function(String field0)? io,
    TResult Function(String field0)? auth,
    TResult Function(String field0)? unimplemented,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case FfiError_Protocol() when protocol != null:
        return protocol(_that.field0);
      case FfiError_Io() when io != null:
        return io(_that.field0);
      case FfiError_Auth() when auth != null:
        return auth(_that.field0);
      case FfiError_Unimplemented() when unimplemented != null:
        return unimplemented(_that.field0);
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
    required TResult Function(String field0) protocol,
    required TResult Function(String field0) io,
    required TResult Function(String field0) auth,
    required TResult Function(String field0) unimplemented,
  }) {
    final _that = this;
    switch (_that) {
      case FfiError_Protocol():
        return protocol(_that.field0);
      case FfiError_Io():
        return io(_that.field0);
      case FfiError_Auth():
        return auth(_that.field0);
      case FfiError_Unimplemented():
        return unimplemented(_that.field0);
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
    TResult? Function(String field0)? protocol,
    TResult? Function(String field0)? io,
    TResult? Function(String field0)? auth,
    TResult? Function(String field0)? unimplemented,
  }) {
    final _that = this;
    switch (_that) {
      case FfiError_Protocol() when protocol != null:
        return protocol(_that.field0);
      case FfiError_Io() when io != null:
        return io(_that.field0);
      case FfiError_Auth() when auth != null:
        return auth(_that.field0);
      case FfiError_Unimplemented() when unimplemented != null:
        return unimplemented(_that.field0);
      case _:
        return null;
    }
  }
}

/// @nodoc

class FfiError_Protocol extends FfiError {
  const FfiError_Protocol(this.field0) : super._();

  @override
  final String field0;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @override
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $FfiError_ProtocolCopyWith<FfiError_Protocol> get copyWith =>
      _$FfiError_ProtocolCopyWithImpl<FfiError_Protocol>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is FfiError_Protocol &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, field0);
  }

  @override
  String toString() {
    return 'FfiError.protocol(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $FfiError_ProtocolCopyWith<$Res>
    implements $FfiErrorCopyWith<$Res> {
  factory $FfiError_ProtocolCopyWith(
          FfiError_Protocol value, $Res Function(FfiError_Protocol) _then) =
      _$FfiError_ProtocolCopyWithImpl;
  @override
  @useResult
  $Res call({String field0});
}

/// @nodoc
class _$FfiError_ProtocolCopyWithImpl<$Res>
    implements $FfiError_ProtocolCopyWith<$Res> {
  _$FfiError_ProtocolCopyWithImpl(this._self, this._then);

  final FfiError_Protocol _self;
  final $Res Function(FfiError_Protocol) _then;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @override
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(FfiError_Protocol(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class FfiError_Io extends FfiError {
  const FfiError_Io(this.field0) : super._();

  @override
  final String field0;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @override
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $FfiError_IoCopyWith<FfiError_Io> get copyWith =>
      _$FfiError_IoCopyWithImpl<FfiError_Io>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is FfiError_Io &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, field0);
  }

  @override
  String toString() {
    return 'FfiError.io(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $FfiError_IoCopyWith<$Res>
    implements $FfiErrorCopyWith<$Res> {
  factory $FfiError_IoCopyWith(
          FfiError_Io value, $Res Function(FfiError_Io) _then) =
      _$FfiError_IoCopyWithImpl;
  @override
  @useResult
  $Res call({String field0});
}

/// @nodoc
class _$FfiError_IoCopyWithImpl<$Res> implements $FfiError_IoCopyWith<$Res> {
  _$FfiError_IoCopyWithImpl(this._self, this._then);

  final FfiError_Io _self;
  final $Res Function(FfiError_Io) _then;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @override
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(FfiError_Io(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class FfiError_Auth extends FfiError {
  const FfiError_Auth(this.field0) : super._();

  @override
  final String field0;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @override
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $FfiError_AuthCopyWith<FfiError_Auth> get copyWith =>
      _$FfiError_AuthCopyWithImpl<FfiError_Auth>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is FfiError_Auth &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, field0);
  }

  @override
  String toString() {
    return 'FfiError.auth(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $FfiError_AuthCopyWith<$Res>
    implements $FfiErrorCopyWith<$Res> {
  factory $FfiError_AuthCopyWith(
          FfiError_Auth value, $Res Function(FfiError_Auth) _then) =
      _$FfiError_AuthCopyWithImpl;
  @override
  @useResult
  $Res call({String field0});
}

/// @nodoc
class _$FfiError_AuthCopyWithImpl<$Res>
    implements $FfiError_AuthCopyWith<$Res> {
  _$FfiError_AuthCopyWithImpl(this._self, this._then);

  final FfiError_Auth _self;
  final $Res Function(FfiError_Auth) _then;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @override
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(FfiError_Auth(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

/// @nodoc

class FfiError_Unimplemented extends FfiError {
  const FfiError_Unimplemented(this.field0) : super._();

  @override
  final String field0;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @override
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $FfiError_UnimplementedCopyWith<FfiError_Unimplemented> get copyWith =>
      _$FfiError_UnimplementedCopyWithImpl<FfiError_Unimplemented>(
          this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is FfiError_Unimplemented &&
            (identical(other.field0, field0) || other.field0 == field0));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, field0);
  }

  @override
  String toString() {
    return 'FfiError.unimplemented(field0: $field0)';
  }
}

/// @nodoc
abstract mixin class $FfiError_UnimplementedCopyWith<$Res>
    implements $FfiErrorCopyWith<$Res> {
  factory $FfiError_UnimplementedCopyWith(FfiError_Unimplemented value,
          $Res Function(FfiError_Unimplemented) _then) =
      _$FfiError_UnimplementedCopyWithImpl;
  @override
  @useResult
  $Res call({String field0});
}

/// @nodoc
class _$FfiError_UnimplementedCopyWithImpl<$Res>
    implements $FfiError_UnimplementedCopyWith<$Res> {
  _$FfiError_UnimplementedCopyWithImpl(this._self, this._then);

  final FfiError_Unimplemented _self;
  final $Res Function(FfiError_Unimplemented) _then;

  /// Create a copy of FfiError
  /// with the given fields replaced by the non-null parameter values.
  @override
  @pragma('vm:prefer-inline')
  $Res call({
    Object? field0 = null,
  }) {
    return _then(FfiError_Unimplemented(
      null == field0
          ? _self.field0
          : field0 // ignore: cast_nullable_to_non_nullable
              as String,
    ));
  }
}

// dart format on
