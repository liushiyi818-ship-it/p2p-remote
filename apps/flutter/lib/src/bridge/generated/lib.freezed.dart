// GENERATED CODE - DO NOT MODIFY BY HAND
// coverage:ignore-file
// ignore_for_file: type=lint, type=warning, deprecated_member_use, deprecated_member_use_from_same_package
// ignore_for_file: unused_element, deprecated_member_use, deprecated_member_use_from_same_package, use_function_type_syntax_for_parameters, unnecessary_const, avoid_init_to_null, invalid_override_different_default_values_named, prefer_expression_function_bodies, annotate_overrides, invalid_annotation_target, unnecessary_question_mark

part of 'lib.dart';

// **************************************************************************
// FreezedGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// dart format off
T _$identity<T>(T value) => value;

/// @nodoc
mixin _$ExternalTextureHandle {
  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType && other is ExternalTextureHandle);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'ExternalTextureHandle()';
  }
}

/// @nodoc
class $ExternalTextureHandleCopyWith<$Res> {
  $ExternalTextureHandleCopyWith(
      ExternalTextureHandle _, $Res Function(ExternalTextureHandle) __);
}

/// Adds pattern-matching-related methods to [ExternalTextureHandle].
extension ExternalTextureHandlePatterns on ExternalTextureHandle {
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
    TResult Function(ExternalTextureHandle_D3d11SharedHandle value)?
        d3D11SharedHandle,
    TResult Function(ExternalTextureHandle_AndroidSurfaceTexture value)?
        androidSurfaceTexture,
    TResult Function(ExternalTextureHandle_Unassigned value)? unassigned,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case ExternalTextureHandle_D3d11SharedHandle()
          when d3D11SharedHandle != null:
        return d3D11SharedHandle(_that);
      case ExternalTextureHandle_AndroidSurfaceTexture()
          when androidSurfaceTexture != null:
        return androidSurfaceTexture(_that);
      case ExternalTextureHandle_Unassigned() when unassigned != null:
        return unassigned(_that);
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
    required TResult Function(ExternalTextureHandle_D3d11SharedHandle value)
        d3D11SharedHandle,
    required TResult Function(ExternalTextureHandle_AndroidSurfaceTexture value)
        androidSurfaceTexture,
    required TResult Function(ExternalTextureHandle_Unassigned value)
        unassigned,
  }) {
    final _that = this;
    switch (_that) {
      case ExternalTextureHandle_D3d11SharedHandle():
        return d3D11SharedHandle(_that);
      case ExternalTextureHandle_AndroidSurfaceTexture():
        return androidSurfaceTexture(_that);
      case ExternalTextureHandle_Unassigned():
        return unassigned(_that);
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
    TResult? Function(ExternalTextureHandle_D3d11SharedHandle value)?
        d3D11SharedHandle,
    TResult? Function(ExternalTextureHandle_AndroidSurfaceTexture value)?
        androidSurfaceTexture,
    TResult? Function(ExternalTextureHandle_Unassigned value)? unassigned,
  }) {
    final _that = this;
    switch (_that) {
      case ExternalTextureHandle_D3d11SharedHandle()
          when d3D11SharedHandle != null:
        return d3D11SharedHandle(_that);
      case ExternalTextureHandle_AndroidSurfaceTexture()
          when androidSurfaceTexture != null:
        return androidSurfaceTexture(_that);
      case ExternalTextureHandle_Unassigned() when unassigned != null:
        return unassigned(_that);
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
    TResult Function(BigInt handle)? d3D11SharedHandle,
    TResult Function(PlatformInt64 textureId)? androidSurfaceTexture,
    TResult Function()? unassigned,
    required TResult orElse(),
  }) {
    final _that = this;
    switch (_that) {
      case ExternalTextureHandle_D3d11SharedHandle()
          when d3D11SharedHandle != null:
        return d3D11SharedHandle(_that.handle);
      case ExternalTextureHandle_AndroidSurfaceTexture()
          when androidSurfaceTexture != null:
        return androidSurfaceTexture(_that.textureId);
      case ExternalTextureHandle_Unassigned() when unassigned != null:
        return unassigned();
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
    required TResult Function(BigInt handle) d3D11SharedHandle,
    required TResult Function(PlatformInt64 textureId) androidSurfaceTexture,
    required TResult Function() unassigned,
  }) {
    final _that = this;
    switch (_that) {
      case ExternalTextureHandle_D3d11SharedHandle():
        return d3D11SharedHandle(_that.handle);
      case ExternalTextureHandle_AndroidSurfaceTexture():
        return androidSurfaceTexture(_that.textureId);
      case ExternalTextureHandle_Unassigned():
        return unassigned();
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
    TResult? Function(BigInt handle)? d3D11SharedHandle,
    TResult? Function(PlatformInt64 textureId)? androidSurfaceTexture,
    TResult? Function()? unassigned,
  }) {
    final _that = this;
    switch (_that) {
      case ExternalTextureHandle_D3d11SharedHandle()
          when d3D11SharedHandle != null:
        return d3D11SharedHandle(_that.handle);
      case ExternalTextureHandle_AndroidSurfaceTexture()
          when androidSurfaceTexture != null:
        return androidSurfaceTexture(_that.textureId);
      case ExternalTextureHandle_Unassigned() when unassigned != null:
        return unassigned();
      case _:
        return null;
    }
  }
}

/// @nodoc

class ExternalTextureHandle_D3d11SharedHandle extends ExternalTextureHandle {
  const ExternalTextureHandle_D3d11SharedHandle({required this.handle})
      : super._();

  final BigInt handle;

  /// Create a copy of ExternalTextureHandle
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $ExternalTextureHandle_D3d11SharedHandleCopyWith<
          ExternalTextureHandle_D3d11SharedHandle>
      get copyWith => _$ExternalTextureHandle_D3d11SharedHandleCopyWithImpl<
          ExternalTextureHandle_D3d11SharedHandle>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is ExternalTextureHandle_D3d11SharedHandle &&
            (identical(other.handle, handle) || other.handle == handle));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, handle);
  }

  @override
  String toString() {
    return 'ExternalTextureHandle.d3D11SharedHandle(handle: $handle)';
  }
}

/// @nodoc
abstract mixin class $ExternalTextureHandle_D3d11SharedHandleCopyWith<$Res>
    implements $ExternalTextureHandleCopyWith<$Res> {
  factory $ExternalTextureHandle_D3d11SharedHandleCopyWith(
          ExternalTextureHandle_D3d11SharedHandle value,
          $Res Function(ExternalTextureHandle_D3d11SharedHandle) _then) =
      _$ExternalTextureHandle_D3d11SharedHandleCopyWithImpl;
  @useResult
  $Res call({BigInt handle});
}

/// @nodoc
class _$ExternalTextureHandle_D3d11SharedHandleCopyWithImpl<$Res>
    implements $ExternalTextureHandle_D3d11SharedHandleCopyWith<$Res> {
  _$ExternalTextureHandle_D3d11SharedHandleCopyWithImpl(this._self, this._then);

  final ExternalTextureHandle_D3d11SharedHandle _self;
  final $Res Function(ExternalTextureHandle_D3d11SharedHandle) _then;

  /// Create a copy of ExternalTextureHandle
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? handle = null,
  }) {
    return _then(ExternalTextureHandle_D3d11SharedHandle(
      handle: null == handle
          ? _self.handle
          : handle // ignore: cast_nullable_to_non_nullable
              as BigInt,
    ));
  }
}

/// @nodoc

class ExternalTextureHandle_AndroidSurfaceTexture
    extends ExternalTextureHandle {
  const ExternalTextureHandle_AndroidSurfaceTexture({required this.textureId})
      : super._();

  final PlatformInt64 textureId;

  /// Create a copy of ExternalTextureHandle
  /// with the given fields replaced by the non-null parameter values.
  @JsonKey(includeFromJson: false, includeToJson: false)
  @pragma('vm:prefer-inline')
  $ExternalTextureHandle_AndroidSurfaceTextureCopyWith<
          ExternalTextureHandle_AndroidSurfaceTexture>
      get copyWith => _$ExternalTextureHandle_AndroidSurfaceTextureCopyWithImpl<
          ExternalTextureHandle_AndroidSurfaceTexture>(this, _$identity);

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is ExternalTextureHandle_AndroidSurfaceTexture &&
            (identical(other.textureId, textureId) ||
                other.textureId == textureId));
  }

  @override
  int get hashCode {
    return Object.hash(runtimeType, textureId);
  }

  @override
  String toString() {
    return 'ExternalTextureHandle.androidSurfaceTexture(textureId: $textureId)';
  }
}

/// @nodoc
abstract mixin class $ExternalTextureHandle_AndroidSurfaceTextureCopyWith<$Res>
    implements $ExternalTextureHandleCopyWith<$Res> {
  factory $ExternalTextureHandle_AndroidSurfaceTextureCopyWith(
          ExternalTextureHandle_AndroidSurfaceTexture value,
          $Res Function(ExternalTextureHandle_AndroidSurfaceTexture) _then) =
      _$ExternalTextureHandle_AndroidSurfaceTextureCopyWithImpl;
  @useResult
  $Res call({PlatformInt64 textureId});
}

/// @nodoc
class _$ExternalTextureHandle_AndroidSurfaceTextureCopyWithImpl<$Res>
    implements $ExternalTextureHandle_AndroidSurfaceTextureCopyWith<$Res> {
  _$ExternalTextureHandle_AndroidSurfaceTextureCopyWithImpl(
      this._self, this._then);

  final ExternalTextureHandle_AndroidSurfaceTexture _self;
  final $Res Function(ExternalTextureHandle_AndroidSurfaceTexture) _then;

  /// Create a copy of ExternalTextureHandle
  /// with the given fields replaced by the non-null parameter values.
  @pragma('vm:prefer-inline')
  $Res call({
    Object? textureId = null,
  }) {
    return _then(ExternalTextureHandle_AndroidSurfaceTexture(
      textureId: null == textureId
          ? _self.textureId
          : textureId // ignore: cast_nullable_to_non_nullable
              as PlatformInt64,
    ));
  }
}

/// @nodoc

class ExternalTextureHandle_Unassigned extends ExternalTextureHandle {
  const ExternalTextureHandle_Unassigned() : super._();

  @override
  bool operator ==(Object other) {
    return identical(this, other) ||
        (other.runtimeType == runtimeType &&
            other is ExternalTextureHandle_Unassigned);
  }

  @override
  int get hashCode => runtimeType.hashCode;

  @override
  String toString() {
    return 'ExternalTextureHandle.unassigned()';
  }
}

// dart format on
