//! 跨语言 FFI 出口契约（M2-4 / M3-1）：
//! - **Windows & Android**：通过 `flutter_rust_bridge` 暴露给 `apps/flutter`（Dart）
//! - **macOS & iOS**：通过 `uniffi` 暴露给 `apps/apple`（Swift，由 Apple 团队对接）
//!
//! 本模块所有 DTO 均为平台无关、可序列化的值类型，避免暴露 Rust 内部生命周期或裸指针。

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pr_core::{CoreError, InputEvent, ProtocolKind, Result, SessionEvent, VideoCodec};
use serde::{Deserialize, Serialize};

/// 跨语言连接配置 DTO。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FfiConnectConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub protocol: ProtocolKind,
    /// Android / AMD 设备建议置为 `true`，强制使用 H.264 4:2:0（payload 123）。
    pub h264_only: bool,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u16,
}

impl FfiConnectConfig {
    pub fn apple_lan_default(host: impl Into<String>, username: Option<String>) -> Self {
        Self {
            host: host.into(),
            port: 5900,
            username,
            protocol: ProtocolKind::AppleScreenSharing,
            h264_only: true,
            width: 1920,
            height: 1080,
            refresh_hz: 60,
        }
    }
}

/// 外部纹理句柄抽象（零拷贝交给 Flutter `Texture` widget）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternalTextureHandle {
    /// Windows D3D11 共享纹理句柄（DXGI/D3D11）。
    D3d11SharedHandle { handle: u64 },
    /// Android `SurfaceTexture` 对应的纹理 ID。
    AndroidSurfaceTexture { texture_id: i64 },
    /// CPU 回退或调试占位。
    Unassigned,
}

/// 当前会话状态快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub session_id: u64,
    pub host: String,
    pub protocol: ProtocolKind,
    pub negotiated_codec: VideoCodec,
    pub texture: ExternalTextureHandle,
    pub connected: bool,
}

/// 供上层 UI 查询当前内核支持的协议清单。
pub fn supported_protocols() -> Vec<ProtocolKind> {
    vec![
        ProtocolKind::AppleScreenSharing,
        ProtocolKind::Rdp,
        ProtocolKind::Vnc,
        ProtocolKind::Ssh,
    ]
}

#[derive(Debug)]
struct SessionRecord {
    config: FfiConnectConfig,
    texture: ExternalTextureHandle,
    connected: bool,
    events: Vec<SessionEvent>,
    last_input_count: usize,
}

/// 线程安全会话管理器（M2 阶段由 `flutter_rust_bridge` 全局实例持有）。
#[derive(Debug, Default, Clone)]
pub struct SessionManager {
    inner: Arc<Mutex<ManagerState>>,
}

#[derive(Debug, Default)]
struct ManagerState {
    next_id: u64,
    sessions: HashMap<u64, SessionRecord>,
}

impl SessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// 创建会话并返回唯一 `session_id`。
    pub fn create_session(&self, config: FfiConnectConfig) -> u64 {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        guard.next_id += 1;
        let id = guard.next_id;
        guard.sessions.insert(
            id,
            SessionRecord {
                config,
                texture: ExternalTextureHandle::Unassigned,
                connected: false,
                events: vec![SessionEvent::Connecting],
                last_input_count: 0,
            },
        );
        id
    }

    /// 绑定平台外部纹理（Windows D3D11 共享句柄 / Android SurfaceTexture）。
    pub fn attach_texture(&self, session_id: u64, texture: ExternalTextureHandle) -> Result<()> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        rec.texture = texture;
        Ok(())
    }

    /// 标记会话进入已连接状态（M2 接入真实传输任务后由内核回调驱动）。
    pub fn mark_connected(&self, session_id: u64) -> Result<SessionSnapshot> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        rec.connected = true;
        rec.events.push(SessionEvent::Connected {
            width: rec.config.width,
            height: rec.config.height,
        });
        Ok(snapshot_from(session_id, rec))
    }

    /// 投递统一输入事件（触控板/直触/键盘均已映射为 `InputEvent`）。
    pub fn send_input(&self, session_id: u64, _event: InputEvent) -> Result<usize> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        rec.last_input_count += 1;
        Ok(rec.last_input_count)
    }

    /// 查询会话快照。
    pub fn snapshot(&self, session_id: u64) -> Result<SessionSnapshot> {
        let guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        Ok(snapshot_from(session_id, rec))
    }

    /// 弹出当前缓存的事件队列（供 Flutter 事件流消费）。
    pub fn drain_events(&self, session_id: u64) -> Result<Vec<SessionEvent>> {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        let rec = guard
            .sessions
            .get_mut(&session_id)
            .ok_or_else(|| CoreError::Protocol(format!("unknown session_id={session_id}")))?;
        Ok(std::mem::take(&mut rec.events))
    }

    /// 关闭并清理会话。
    pub fn close_session(&self, session_id: u64) -> bool {
        let mut guard = self.inner.lock().expect("session manager poisoned");
        guard.sessions.remove(&session_id).is_some()
    }
}

fn snapshot_from(session_id: u64, rec: &SessionRecord) -> SessionSnapshot {
    let negotiated_codec = if rec.config.h264_only {
        VideoCodec::H264
    } else {
        VideoCodec::Hevc
    };
    SessionSnapshot {
        session_id,
        host: rec.config.host.clone(),
        protocol: rec.config.protocol,
        negotiated_codec,
        texture: rec.texture,
        connected: rec.connected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_lifecycle_and_texture_binding() {
        let mgr = SessionManager::new();
        let cfg = FfiConnectConfig::apple_lan_default("mac.local", Some("dev".into()));
        let sid = mgr.create_session(cfg);

        mgr.attach_texture(
            sid,
            ExternalTextureHandle::AndroidSurfaceTexture { texture_id: 42 },
        )
        .unwrap();
        let snap = mgr.mark_connected(sid).unwrap();
        assert!(snap.connected);
        assert_eq!(snap.negotiated_codec, VideoCodec::H264);
        assert_eq!(
            snap.texture,
            ExternalTextureHandle::AndroidSurfaceTexture { texture_id: 42 }
        );

        let count = mgr
            .send_input(sid, InputEvent::PointerMove { x: 100, y: 200 })
            .unwrap();
        assert_eq!(count, 1);

        let events = mgr.drain_events(sid).unwrap();
        assert_eq!(events.len(), 2);
        assert!(mgr.close_session(sid));
        assert!(mgr.snapshot(sid).is_err());
    }
}
