#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
// EXTRA BEGIN
typedef struct DartCObject *WireSyncRust2DartDco;
typedef struct WireSyncRust2DartSse {
  uint8_t *ptr;
  int32_t len;
} WireSyncRust2DartSse;

typedef int64_t DartPort;
typedef bool (*DartPostCObjectFnType)(DartPort port_id, void *message);
void store_dart_post_cobject(DartPostCObjectFnType ptr);
// EXTRA END
typedef struct _Dart_Handle* Dart_Handle;

/**
 * 默认 UDP 打洞等待窗口（毫秒）。
 */
#define DEFAULT_FFI_PUNCH_WINDOW_MS 1500

typedef struct wire_cst_list_prim_u_8_strict {
  uint8_t *ptr;
  int32_t len;
} wire_cst_list_prim_u_8_strict;

typedef struct wire_cst_device_profile {
  struct wire_cst_list_prim_u_8_strict *id;
  struct wire_cst_list_prim_u_8_strict *name;
  struct wire_cst_list_prim_u_8_strict *host;
  uint16_t port;
  int32_t protocol;
  struct wire_cst_list_prim_u_8_strict *username;
  struct wire_cst_list_prim_u_8_strict *group;
  bool h264_only;
} wire_cst_device_profile;

typedef struct wire_cst_list_device_profile {
  struct wire_cst_device_profile *ptr;
  int32_t len;
} wire_cst_list_device_profile;

typedef struct wire_cst_list_prim_i_16_loose {
  int16_t *ptr;
  int32_t len;
} wire_cst_list_prim_i_16_loose;

typedef struct wire_cst_ExternalTextureHandle_D3d11SharedHandle {
  uint64_t handle;
} wire_cst_ExternalTextureHandle_D3d11SharedHandle;

typedef struct wire_cst_ExternalTextureHandle_AndroidSurfaceTexture {
  int64_t texture_id;
} wire_cst_ExternalTextureHandle_AndroidSurfaceTexture;

typedef union ExternalTextureHandleKind {
  struct wire_cst_ExternalTextureHandle_D3d11SharedHandle D3d11SharedHandle;
  struct wire_cst_ExternalTextureHandle_AndroidSurfaceTexture AndroidSurfaceTexture;
} ExternalTextureHandleKind;

typedef struct wire_cst_external_texture_handle {
  int32_t tag;
  union ExternalTextureHandleKind kind;
} wire_cst_external_texture_handle;

typedef struct wire_cst_list_String {
  struct wire_cst_list_prim_u_8_strict **ptr;
  int32_t len;
} wire_cst_list_String;

typedef struct wire_cst_ffi_connect_config {
  struct wire_cst_list_prim_u_8_strict *host;
  uint16_t port;
  struct wire_cst_list_prim_u_8_strict *username;
  int32_t protocol;
  bool h264_only;
  uint32_t width;
  uint32_t height;
  uint16_t refresh_hz;
  struct wire_cst_list_String *tls_cert_sha256_pins;
} wire_cst_ffi_connect_config;

typedef struct wire_cst_InputEvent_PointerMove {
  int32_t x;
  int32_t y;
} wire_cst_InputEvent_PointerMove;

typedef struct wire_cst_InputEvent_PointerButton {
  uint8_t button;
  bool pressed;
  int32_t x;
  int32_t y;
} wire_cst_InputEvent_PointerButton;

typedef struct wire_cst_InputEvent_Scroll {
  int32_t dx;
  int32_t dy;
} wire_cst_InputEvent_Scroll;

typedef struct wire_cst_InputEvent_Key {
  uint32_t keysym;
  uint32_t keycode;
  bool pressed;
} wire_cst_InputEvent_Key;

typedef union InputEventKind {
  struct wire_cst_InputEvent_PointerMove PointerMove;
  struct wire_cst_InputEvent_PointerButton PointerButton;
  struct wire_cst_InputEvent_Scroll Scroll;
  struct wire_cst_InputEvent_Key Key;
} InputEventKind;

typedef struct wire_cst_input_event {
  int32_t tag;
  union InputEventKind kind;
} wire_cst_input_event;

typedef struct wire_cst_ffi_p_2_p_tunnel_state {
  bool active;
  int32_t path;
  struct wire_cst_list_prim_u_8_strict *room;
  struct wire_cst_list_prim_u_8_strict *peer_addr;
  struct wire_cst_list_prim_u_8_strict *local_listen_addr;
  struct wire_cst_list_prim_u_8_strict *target_addr;
} wire_cst_ffi_p_2_p_tunnel_state;

typedef struct wire_cst_session_snapshot {
  uint64_t session_id;
  struct wire_cst_list_prim_u_8_strict *host;
  int32_t protocol;
  int32_t negotiated_codec;
  uint32_t width;
  uint32_t height;
  struct wire_cst_external_texture_handle texture;
  bool connected;
} wire_cst_session_snapshot;

typedef struct wire_cst_ffi_p_2_p_guest_config {
  struct wire_cst_list_prim_u_8_strict *server;
  struct wire_cst_list_prim_u_8_strict *room;
  struct wire_cst_list_prim_u_8_strict *token;
  struct wire_cst_list_prim_u_8_strict *listen;
  uint64_t punch_window_ms;
  bool force_relay;
} wire_cst_ffi_p_2_p_guest_config;

typedef struct wire_cst_ffi_p_2_p_host_config {
  struct wire_cst_list_prim_u_8_strict *server;
  struct wire_cst_list_prim_u_8_strict *room;
  struct wire_cst_list_prim_u_8_strict *token;
  struct wire_cst_list_prim_u_8_strict *target;
  uint64_t punch_window_ms;
  bool force_relay;
} wire_cst_ffi_p_2_p_host_config;

typedef struct wire_cst_list_prim_u_8_loose {
  uint8_t *ptr;
  int32_t len;
} wire_cst_list_prim_u_8_loose;

typedef struct wire_cst_ffi_device_info {
  struct wire_cst_list_prim_u_8_strict *instance_name;
  struct wire_cst_list_prim_u_8_strict *hostname;
  uint16_t port;
  int32_t protocol;
} wire_cst_ffi_device_info;

typedef struct wire_cst_list_ffi_device_info {
  struct wire_cst_ffi_device_info *ptr;
  int32_t len;
} wire_cst_list_ffi_device_info;

typedef struct wire_cst_list_prim_i_16_strict {
  int16_t *ptr;
  int32_t len;
} wire_cst_list_prim_i_16_strict;

typedef struct wire_cst_list_protocol_kind {
  int32_t *ptr;
  int32_t len;
} wire_cst_list_protocol_kind;

typedef struct wire_cst_SessionEvent_Connected {
  uint32_t width;
  uint32_t height;
} wire_cst_SessionEvent_Connected;

typedef struct wire_cst_SessionEvent_Disconnected {
  struct wire_cst_list_prim_u_8_strict *reason;
} wire_cst_SessionEvent_Disconnected;

typedef struct wire_cst_SessionEvent_ClipboardText {
  struct wire_cst_list_prim_u_8_strict *field0;
} wire_cst_SessionEvent_ClipboardText;

typedef struct wire_cst_SessionEvent_HostCertificate {
  struct wire_cst_list_prim_u_8_strict *certificate_der;
  struct wire_cst_list_prim_u_8_strict *fingerprint_sha256;
} wire_cst_SessionEvent_HostCertificate;

typedef struct wire_cst_SessionEvent_AudioPcm {
  uint32_t sample_rate;
  uint16_t channels;
  uint32_t timestamp;
  struct wire_cst_list_prim_i_16_strict *pcm;
} wire_cst_SessionEvent_AudioPcm;

typedef struct wire_cst_SessionEvent_AudioVolume {
  uint16_t left;
  uint16_t right;
} wire_cst_SessionEvent_AudioVolume;

typedef struct wire_cst_SessionEvent_AudioPitch {
  uint32_t pitch;
} wire_cst_SessionEvent_AudioPitch;

typedef struct wire_cst_SessionEvent_Frame {
  uint32_t width;
  uint32_t height;
  struct wire_cst_list_prim_u_8_strict *rgba;
} wire_cst_SessionEvent_Frame;

typedef struct wire_cst_SessionEvent_FramePatch {
  uint32_t x;
  uint32_t y;
  uint32_t width;
  uint32_t height;
  struct wire_cst_list_prim_u_8_strict *rgba;
} wire_cst_SessionEvent_FramePatch;

typedef struct wire_cst_SessionEvent_PointerPosition {
  uint16_t x;
  uint16_t y;
} wire_cst_SessionEvent_PointerPosition;

typedef struct wire_cst_SessionEvent_PointerBitmap {
  uint16_t width;
  uint16_t height;
  uint16_t hotspot_x;
  uint16_t hotspot_y;
  struct wire_cst_list_prim_u_8_strict *rgba;
} wire_cst_SessionEvent_PointerBitmap;

typedef union SessionEventKind {
  struct wire_cst_SessionEvent_Connected Connected;
  struct wire_cst_SessionEvent_Disconnected Disconnected;
  struct wire_cst_SessionEvent_ClipboardText ClipboardText;
  struct wire_cst_SessionEvent_HostCertificate HostCertificate;
  struct wire_cst_SessionEvent_AudioPcm AudioPcm;
  struct wire_cst_SessionEvent_AudioVolume AudioVolume;
  struct wire_cst_SessionEvent_AudioPitch AudioPitch;
  struct wire_cst_SessionEvent_Frame Frame;
  struct wire_cst_SessionEvent_FramePatch FramePatch;
  struct wire_cst_SessionEvent_PointerPosition PointerPosition;
  struct wire_cst_SessionEvent_PointerBitmap PointerBitmap;
} SessionEventKind;

typedef struct wire_cst_session_event {
  int32_t tag;
  union SessionEventKind kind;
} wire_cst_session_event;

typedef struct wire_cst_list_session_event {
  struct wire_cst_session_event *ptr;
  int32_t len;
} wire_cst_list_session_event;

typedef struct wire_cst_session_record {
  struct wire_cst_ffi_connect_config config;
  struct wire_cst_external_texture_handle texture;
  bool connected;
  struct wire_cst_list_session_event *events;
  uintptr_t last_input_count;
  uintptr_t *control;
} wire_cst_session_record;

typedef struct wire_cst_record_u_64_session_record {
  uint64_t field0;
  struct wire_cst_session_record field1;
} wire_cst_record_u_64_session_record;

typedef struct wire_cst_list_record_u_64_session_record {
  struct wire_cst_record_u_64_session_record *ptr;
  int32_t len;
} wire_cst_list_record_u_64_session_record;

typedef struct wire_cst_list_session_snapshot {
  struct wire_cst_session_snapshot *ptr;
  int32_t len;
} wire_cst_list_session_snapshot;

typedef struct wire_cst_audio_volume {
  uint16_t left;
  uint16_t right;
} wire_cst_audio_volume;

typedef struct wire_cst_FfiError_Protocol {
  struct wire_cst_list_prim_u_8_strict *field0;
} wire_cst_FfiError_Protocol;

typedef struct wire_cst_FfiError_Io {
  struct wire_cst_list_prim_u_8_strict *field0;
} wire_cst_FfiError_Io;

typedef struct wire_cst_FfiError_Auth {
  struct wire_cst_list_prim_u_8_strict *field0;
} wire_cst_FfiError_Auth;

typedef struct wire_cst_FfiError_Unimplemented {
  struct wire_cst_list_prim_u_8_strict *field0;
} wire_cst_FfiError_Unimplemented;

typedef union FfiErrorKind {
  struct wire_cst_FfiError_Protocol Protocol;
  struct wire_cst_FfiError_Io Io;
  struct wire_cst_FfiError_Auth Auth;
  struct wire_cst_FfiError_Unimplemented Unimplemented;
} FfiErrorKind;

typedef struct wire_cst_ffi_error {
  int32_t tag;
  union FfiErrorKind kind;
} wire_cst_ffi_error;

typedef struct wire_cst_ffi_host_trust_result {
  bool trusted;
  bool is_new_host;
  struct wire_cst_list_prim_u_8_strict *fingerprint_sha256;
  struct wire_cst_list_prim_u_8_strict *previous_fingerprint_sha256;
} wire_cst_ffi_host_trust_result;

typedef struct wire_cst_manager_state {
  uint64_t next_id;
  struct wire_cst_list_record_u_64_session_record *sessions;
} wire_cst_manager_state;

WireSyncRust2DartDco frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_auto_accessor_get_devices(uintptr_t that);

WireSyncRust2DartDco frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_auto_accessor_set_devices(uintptr_t that,
                                                                                                                struct wire_cst_list_device_profile *devices);

void frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_default(int64_t port_);

void frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_filter_by_protocol(int64_t port_,
                                                                                         uintptr_t that,
                                                                                         int32_t protocol);

void frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_list_devices(int64_t port_,
                                                                                   uintptr_t that);

void frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_load_from_path(int64_t port_,
                                                                                     struct wire_cst_list_prim_u_8_strict *path);

void frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_new(int64_t port_);

void frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_remove(int64_t port_,
                                                                             uintptr_t that,
                                                                             struct wire_cst_list_prim_u_8_strict *id);

void frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_save_to_path(int64_t port_,
                                                                                   uintptr_t that,
                                                                                   struct wire_cst_list_prim_u_8_strict *path);

void frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_upsert(int64_t port_,
                                                                             uintptr_t that,
                                                                             struct wire_cst_device_profile *profile);

void frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_close(int64_t port_, uintptr_t that);

void frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_flush(int64_t port_, uintptr_t that);

void frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_open(int64_t port_);

void frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_pitch(int64_t port_, uintptr_t that);

void frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_set_pitch(int64_t port_,
                                                                     uintptr_t that,
                                                                     uint32_t pitch);

void frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_set_volume(int64_t port_,
                                                                      uintptr_t that,
                                                                      uint16_t left,
                                                                      uint16_t right);

void frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_volume(int64_t port_, uintptr_t that);

void frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_write_pcm(int64_t port_,
                                                                     uintptr_t that,
                                                                     uint32_t sample_rate,
                                                                     uint16_t channels,
                                                                     uint32_t timestamp,
                                                                     struct wire_cst_list_prim_i_16_loose *pcm);

void frbgen_p2p_remote_flutter_wire__crate__p2p__FfiP2PTunnel_state(int64_t port_, uintptr_t that);

void frbgen_p2p_remote_flutter_wire__crate__p2p__FfiP2PTunnel_stop(int64_t port_, uintptr_t that);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_attach_texture(int64_t port_,
                                                                          uintptr_t that,
                                                                          uint64_t session_id,
                                                                          struct wire_cst_external_texture_handle *texture);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_close_session(int64_t port_,
                                                                         uintptr_t that,
                                                                         uint64_t session_id);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_create_session(int64_t port_,
                                                                          uintptr_t that,
                                                                          struct wire_cst_ffi_connect_config *config,
                                                                          struct wire_cst_list_prim_u_8_strict *password);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_default(int64_t port_);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_detach_texture(int64_t port_,
                                                                          uintptr_t that,
                                                                          uint64_t session_id);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_drain_events(int64_t port_,
                                                                        uintptr_t that,
                                                                        uint64_t session_id);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_list_snapshots(int64_t port_,
                                                                          uintptr_t that);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_mark_connected(int64_t port_,
                                                                          uintptr_t that,
                                                                          uint64_t session_id);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_new(int64_t port_);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_send_clipboard_text(int64_t port_,
                                                                               uintptr_t that,
                                                                               uint64_t session_id,
                                                                               struct wire_cst_list_prim_u_8_strict *text);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_send_input(int64_t port_,
                                                                      uintptr_t that,
                                                                      uint64_t session_id,
                                                                      struct wire_cst_input_event *event);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_snapshot(int64_t port_,
                                                                    uintptr_t that,
                                                                    uint64_t session_id);

void frbgen_p2p_remote_flutter_wire__crate__SessionManager_update_display(int64_t port_,
                                                                          uintptr_t that,
                                                                          uint64_t session_id,
                                                                          uint32_t width,
                                                                          uint32_t height,
                                                                          uint16_t refresh_hz);

void frbgen_p2p_remote_flutter_wire__crate__audio_backend_name(int64_t port_);

void frbgen_p2p_remote_flutter_wire__crate__connect_config_from_json(int64_t port_,
                                                                     struct wire_cst_list_prim_u_8_strict *json);

void frbgen_p2p_remote_flutter_wire__crate__discover_lan_devices(int64_t port_,
                                                                 uint64_t timeout_ms);

void frbgen_p2p_remote_flutter_wire__crate__encode_input_for_protocol(int64_t port_,
                                                                      int32_t protocol,
                                                                      struct wire_cst_input_event *event);

void frbgen_p2p_remote_flutter_wire__crate__ffi_connect_config_describe_backend(int64_t port_,
                                                                                struct wire_cst_ffi_connect_config *that);

void frbgen_p2p_remote_flutter_wire__crate__ffi_connect_config_to_apple_display_packet(int64_t port_,
                                                                                       struct wire_cst_ffi_connect_config *that);

void frbgen_p2p_remote_flutter_wire__crate__ffi_connect_config_to_media_offer(int64_t port_,
                                                                              struct wire_cst_ffi_connect_config *that);

void frbgen_p2p_remote_flutter_wire__crate__known_hosts_store_load(int64_t port_,
                                                                   struct wire_cst_list_prim_u_8_strict *path);

void frbgen_p2p_remote_flutter_wire__crate__manager_state_default(int64_t port_);

void frbgen_p2p_remote_flutter_wire__crate__p2p__p2p_guest_config_from_json(int64_t port_,
                                                                            struct wire_cst_list_prim_u_8_strict *json);

void frbgen_p2p_remote_flutter_wire__crate__p2p__p2p_host_config_from_json(int64_t port_,
                                                                           struct wire_cst_list_prim_u_8_strict *json);

void frbgen_p2p_remote_flutter_wire__crate__p2p__p2p_tunnel_state_to_json(int64_t port_,
                                                                          struct wire_cst_ffi_p_2_p_tunnel_state *state);

void frbgen_p2p_remote_flutter_wire__crate__recommended_decoder_h264_only(int64_t port_,
                                                                          int32_t backend);

void frbgen_p2p_remote_flutter_wire__crate__snapshot_to_json(int64_t port_,
                                                             struct wire_cst_session_snapshot *snapshot);

void frbgen_p2p_remote_flutter_wire__crate__p2p__start_p2p_guest(int64_t port_,
                                                                 struct wire_cst_ffi_p_2_p_guest_config *config);

void frbgen_p2p_remote_flutter_wire__crate__p2p__start_p2p_host(int64_t port_,
                                                                struct wire_cst_ffi_p_2_p_host_config *config);

void frbgen_p2p_remote_flutter_wire__crate__supported_protocols(int64_t port_);

void frbgen_p2p_remote_flutter_wire__crate__trust_host_key_tofu(int64_t port_,
                                                                uintptr_t store,
                                                                struct wire_cst_list_prim_u_8_strict *path,
                                                                struct wire_cst_list_prim_u_8_strict *host,
                                                                uint16_t port,
                                                                struct wire_cst_list_prim_u_8_loose *public_key_der);

void frbgen_p2p_remote_flutter_wire__crate__verify_host_key_tofu(int64_t port_,
                                                                 uintptr_t store,
                                                                 struct wire_cst_list_prim_u_8_strict *host,
                                                                 uint16_t port,
                                                                 struct wire_cst_list_prim_u_8_loose *public_key_der);

void frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerDeviceStore(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerDeviceStore(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerFfiAudioPlayer(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerFfiAudioPlayer(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerFfiP2pTunnel(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerFfiP2pTunnel(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerKnownHostsStore(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerKnownHostsStore(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerMediaStreamOffer(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerMediaStreamOffer(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionControl(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionControl(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionManager(const void *ptr);

void frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionManager(const void *ptr);

uintptr_t *frbgen_p2p_remote_flutter_cst_new_box_autoadd_Auto_Owned_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionControl(uintptr_t value);

struct wire_cst_device_profile *frbgen_p2p_remote_flutter_cst_new_box_autoadd_device_profile(void);

struct wire_cst_external_texture_handle *frbgen_p2p_remote_flutter_cst_new_box_autoadd_external_texture_handle(void);

struct wire_cst_ffi_connect_config *frbgen_p2p_remote_flutter_cst_new_box_autoadd_ffi_connect_config(void);

struct wire_cst_ffi_p_2_p_guest_config *frbgen_p2p_remote_flutter_cst_new_box_autoadd_ffi_p_2_p_guest_config(void);

struct wire_cst_ffi_p_2_p_host_config *frbgen_p2p_remote_flutter_cst_new_box_autoadd_ffi_p_2_p_host_config(void);

struct wire_cst_ffi_p_2_p_tunnel_state *frbgen_p2p_remote_flutter_cst_new_box_autoadd_ffi_p_2_p_tunnel_state(void);

struct wire_cst_input_event *frbgen_p2p_remote_flutter_cst_new_box_autoadd_input_event(void);

struct wire_cst_session_snapshot *frbgen_p2p_remote_flutter_cst_new_box_autoadd_session_snapshot(void);

struct wire_cst_list_String *frbgen_p2p_remote_flutter_cst_new_list_String(int32_t len);

struct wire_cst_list_device_profile *frbgen_p2p_remote_flutter_cst_new_list_device_profile(int32_t len);

struct wire_cst_list_ffi_device_info *frbgen_p2p_remote_flutter_cst_new_list_ffi_device_info(int32_t len);

struct wire_cst_list_prim_i_16_loose *frbgen_p2p_remote_flutter_cst_new_list_prim_i_16_loose(int32_t len);

struct wire_cst_list_prim_i_16_strict *frbgen_p2p_remote_flutter_cst_new_list_prim_i_16_strict(int32_t len);

struct wire_cst_list_prim_u_8_loose *frbgen_p2p_remote_flutter_cst_new_list_prim_u_8_loose(int32_t len);

struct wire_cst_list_prim_u_8_strict *frbgen_p2p_remote_flutter_cst_new_list_prim_u_8_strict(int32_t len);

struct wire_cst_list_protocol_kind *frbgen_p2p_remote_flutter_cst_new_list_protocol_kind(int32_t len);

struct wire_cst_list_record_u_64_session_record *frbgen_p2p_remote_flutter_cst_new_list_record_u_64_session_record(int32_t len);

struct wire_cst_list_session_event *frbgen_p2p_remote_flutter_cst_new_list_session_event(int32_t len);

struct wire_cst_list_session_snapshot *frbgen_p2p_remote_flutter_cst_new_list_session_snapshot(int32_t len);
static int64_t dummy_method_to_enforce_bundling(void) {
    int64_t dummy_var = 0;
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_box_autoadd_Auto_Owned_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionControl);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_box_autoadd_device_profile);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_box_autoadd_external_texture_handle);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_box_autoadd_ffi_connect_config);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_box_autoadd_ffi_p_2_p_guest_config);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_box_autoadd_ffi_p_2_p_host_config);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_box_autoadd_ffi_p_2_p_tunnel_state);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_box_autoadd_input_event);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_box_autoadd_session_snapshot);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_String);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_device_profile);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_ffi_device_info);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_prim_i_16_loose);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_prim_i_16_strict);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_prim_u_8_loose);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_prim_u_8_strict);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_protocol_kind);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_record_u_64_session_record);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_session_event);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_cst_new_list_session_snapshot);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerDeviceStore);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerFfiAudioPlayer);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerFfiP2pTunnel);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerKnownHostsStore);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerMediaStreamOffer);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionControl);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_decrement_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionManager);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerDeviceStore);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerFfiAudioPlayer);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerFfiP2pTunnel);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerKnownHostsStore);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerMediaStreamOffer);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionControl);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_rust_arc_increment_strong_count_RustOpaque_flutter_rust_bridgefor_generatedRustAutoOpaqueInnerSessionManager);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_close);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_flush);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_open);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_pitch);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_set_pitch);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_set_volume);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_volume);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__FfiAudioPlayer_write_pcm);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_attach_texture);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_close_session);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_create_session);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_default);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_detach_texture);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_drain_events);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_list_snapshots);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_mark_connected);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_new);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_send_clipboard_text);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_send_input);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_snapshot);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__SessionManager_update_display);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__audio_backend_name);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__connect_config_from_json);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_auto_accessor_get_devices);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_auto_accessor_set_devices);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_default);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_filter_by_protocol);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_list_devices);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_load_from_path);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_new);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_remove);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_save_to_path);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__device_store__DeviceStore_upsert);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__discover_lan_devices);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__encode_input_for_protocol);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__ffi_connect_config_describe_backend);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__ffi_connect_config_to_apple_display_packet);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__ffi_connect_config_to_media_offer);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__known_hosts_store_load);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__manager_state_default);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__p2p__FfiP2PTunnel_state);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__p2p__FfiP2PTunnel_stop);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__p2p__p2p_guest_config_from_json);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__p2p__p2p_host_config_from_json);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__p2p__p2p_tunnel_state_to_json);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__p2p__start_p2p_guest);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__p2p__start_p2p_host);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__recommended_decoder_h264_only);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__snapshot_to_json);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__supported_protocols);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__trust_host_key_tofu);
    dummy_var ^= ((int64_t) (void*) frbgen_p2p_remote_flutter_wire__crate__verify_host_key_tofu);
    dummy_var ^= ((int64_t) (void*) store_dart_post_cobject);
    return dummy_var;
}
