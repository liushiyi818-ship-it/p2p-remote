//! 断线重连退避策略、心跳超时检测与会话清理（M1-8）。

use std::time::{Duration, Instant};

use crate::keyboard::ModifierState;

/// 指数退避重连策略。
#[derive(Debug, Clone)]
pub struct ReconnectPolicy {
    pub base_delay: Duration,
    pub max_delay: Duration,
    pub max_attempts: u32,
    attempts: u32,
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(15),
            max_attempts: 10,
            attempts: 0,
        }
    }
}

impl ReconnectPolicy {
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// 返回下一次重连等待时长；若超过 `max_attempts` 返回 `None`。
    pub fn next_delay(&mut self) -> Option<Duration> {
        if self.attempts >= self.max_attempts {
            return None;
        }
        let shift = self.attempts.min(16);
        let delay = self
            .base_delay
            .saturating_mul(1u32 << shift)
            .min(self.max_delay);
        self.attempts += 1;
        Some(delay)
    }

    /// 连接恢复成功后重置计数器。
    pub fn reset(&mut self) {
        self.attempts = 0;
    }
}

/// 心跳超时监测器。
#[derive(Debug, Clone)]
pub struct HeartbeatMonitor {
    timeout: Duration,
    last_seen: Instant,
}

impl HeartbeatMonitor {
    pub fn new(timeout: Duration) -> Self {
        Self {
            timeout,
            last_seen: Instant::now(),
        }
    }

    pub fn record_activity(&mut self, now: Instant) {
        self.last_seen = now;
    }

    pub fn is_expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_seen) >= self.timeout
    }
}

/// 断线或重连前清理本地修饰键状态，防止远端粘键。
pub fn cleanup_session_keys(modifiers: &mut ModifierState) {
    modifiers.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exponential_backoff_caps_and_resets() {
        let mut policy = ReconnectPolicy {
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(2),
            max_attempts: 4,
            attempts: 0,
        };
        assert_eq!(policy.next_delay(), Some(Duration::from_millis(500)));
        assert_eq!(policy.next_delay(), Some(Duration::from_secs(1)));
        assert_eq!(policy.next_delay(), Some(Duration::from_secs(2)));
        assert_eq!(policy.next_delay(), Some(Duration::from_secs(2)));
        assert_eq!(policy.next_delay(), None);

        policy.reset();
        assert_eq!(policy.attempts(), 0);
        assert_eq!(policy.next_delay(), Some(Duration::from_millis(500)));
    }

    #[test]
    fn heartbeat_detects_timeout_and_cleanup_clears_modifiers() {
        let base = Instant::now();
        let mut hb = HeartbeatMonitor::new(Duration::from_secs(5));
        hb.record_activity(base);
        assert!(!hb.is_expired(base + Duration::from_secs(4)));
        assert!(hb.is_expired(base + Duration::from_secs(5)));

        let mut mods = ModifierState {
            shift: true,
            ctrl: true,
            alt: false,
            meta: true,
        };
        cleanup_session_keys(&mut mods);
        assert_eq!(mods.to_bitmask(), 0);
    }
}
