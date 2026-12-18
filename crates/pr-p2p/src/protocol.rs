//! 控制面协议：JSON 行消息、房间令牌 HMAC 证明与十六进制工具。
//!
//! 令牌只在两端持有，服务端只转发双方互相校验的 HMAC 证明，不保存明文令牌。

use hmac::{Hmac, Mac};
use pr_core::{CoreError, Result};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const PROTOCOL_VERSION: u8 = 1;

const ROOM_MAX_LEN: usize = 64;
const CONTROL_LINE_MAX_LEN: usize = 16 * 1024;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Host,
    Guest,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    /// 控制连接的第一条消息，服务端随后发送 `hello` 挑战。
    Control,
    HostRegister {
        room: String,
        nonce: String,
    },
    GuestJoin {
        room: String,
        nonce: String,
        proof: String,
    },
    HostDecision {
        accept: bool,
        proof: String,
    },
    GuestReady,
    PunchResult {
        ok: bool,
    },
    /// 在独立的中继数据连接上作为第一条消息发送。
    RelayJoin {
        token: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Hello {
        nonce: String,
        version: u8,
    },
    Registered {
        room: String,
    },
    GuestPending {
        nonce: String,
        proof: String,
        server_nonce: String,
    },
    Accepted {
        host_nonce: String,
        proof: String,
    },
    Rejected {
        reason: String,
    },
    Punch {
        session_id: String,
        candidates: Vec<String>,
    },
    PathDirect {
        session_id: String,
    },
    PathRelay {
        relay_token: String,
    },
    Error {
        message: String,
    },
}

pub fn validate_room(room: &str) -> Result<()> {
    if room.is_empty() || room.len() > ROOM_MAX_LEN {
        return Err(CoreError::Protocol(format!(
            "room id must be 1..={ROOM_MAX_LEN} bytes"
        )));
    }
    if !room
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@'))
    {
        return Err(CoreError::Protocol(
            "room id may only contain ASCII letters, digits, '-', '_', '.' and '@'".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_token(token: &str) -> Result<()> {
    if token.is_empty() || token.len() > 256 {
        return Err(CoreError::Protocol(
            "room token must be 1..=256 bytes".to_string(),
        ));
    }
    Ok(())
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    hex_encode(&buf)
}

pub fn random_nonzero_u64() -> u64 {
    loop {
        let value = rand::thread_rng().next_u64();
        if value != 0 {
            return value;
        }
    }
}

pub fn hex_u64(value: u64) -> String {
    format!("{value:016x}")
}

pub fn parse_session_id(raw: &str) -> Result<u64> {
    u64::from_str_radix(raw, 16)
        .map_err(|_| CoreError::Protocol(format!("invalid session id '{raw}'")))
}

fn proof(token: &str, purpose: &str, value: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(token.as_bytes())
        .expect("HMAC-SHA256 accepts keys of any length");
    mac.update(purpose.as_bytes());
    mac.update(b":");
    mac.update(value.as_bytes());
    hex_encode(&mac.finalize().into_bytes())
}

/// 访客证明：`HMAC(token, "guest:" + server_nonce + ":" + guest_nonce)`。
pub fn guest_proof(token: &str, server_nonce: &str, guest_nonce: &str) -> String {
    proof(token, "guest", &format!("{server_nonce}:{guest_nonce}"))
}

/// 主机证明：`HMAC(token, "host:" + guest_nonce)`。
pub fn host_proof(token: &str, guest_nonce: &str) -> String {
    proof(token, "host", guest_nonce)
}

pub fn client_nonce() -> String {
    random_hex(16)
}

/// 逐字节读取一行 JSON，避免预读吞掉中继连接后续的隧道数据。
pub async fn read_json_line<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String> {
    let mut buf = Vec::with_capacity(128);
    loop {
        let byte = reader.read_u8().await?;
        if byte == b'\n' {
            break;
        }
        if byte == b'\r' {
            continue;
        }
        if buf.len() >= CONTROL_LINE_MAX_LEN {
            return Err(CoreError::Protocol(format!(
                "control line exceeds {CONTROL_LINE_MAX_LEN} bytes"
            )));
        }
        buf.push(byte);
    }
    String::from_utf8(buf).map_err(|_| CoreError::Protocol("control line is not UTF-8".into()))
}

pub async fn write_json_line<W: AsyncWrite + Unpin, T: Serialize>(
    writer: &mut W,
    message: &T,
) -> Result<()> {
    let mut line = serde_json::to_string(message)
        .map_err(|e| CoreError::Protocol(format!("failed to encode JSON message: {e}")))?;
    line.push('\n');
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_and_token_validation() {
        assert!(validate_room("living-room_01").is_ok());
        assert!(validate_room("").is_err());
        assert!(validate_room("bad room").is_err());
        assert!(validate_room(&"x".repeat(ROOM_MAX_LEN + 1)).is_err());
        assert!(validate_token("secret").is_ok());
        assert!(validate_token("").is_err());
    }

    #[test]
    fn proofs_are_bound_to_token_and_nonces() {
        let guest = guest_proof("token-a", "srv-nonce", "guest-nonce");
        assert_eq!(guest, guest_proof("token-a", "srv-nonce", "guest-nonce"));
        assert_ne!(guest, guest_proof("token-b", "srv-nonce", "guest-nonce"));
        assert_ne!(guest, guest_proof("token-a", "other-srv", "guest-nonce"));
        assert_ne!(guest, guest_proof("token-a", "srv-nonce", "other-guest"));

        let host = host_proof("token-a", "guest-nonce");
        assert_eq!(host, host_proof("token-a", "guest-nonce"));
        assert_ne!(host, host_proof("token-b", "guest-nonce"));
        assert_ne!(host, host_proof("token-a", "other-guest"));
    }

    #[test]
    fn reply_serialization_roundtrip() {
        let msg = ServerMsg::Punch {
            session_id: hex_u64(42),
            candidates: vec!["127.0.0.1:5000".into()],
        };
        let json = serde_json::to_string(&msg).unwrap();
        assert!(json.contains("\"type\":\"punch\""));
        let decoded: ServerMsg = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, msg);

        let join = ClientMsg::GuestJoin {
            room: "room".into(),
            nonce: "n".into(),
            proof: "p".into(),
        };
        let json = serde_json::to_string(&join).unwrap();
        assert!(json.contains("\"type\":\"guest_join\""));
        let decoded: ClientMsg = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, join);
    }

    #[test]
    fn session_id_hex_roundtrip() {
        let value = 0x0123_4567_89ab_cdef;
        assert_eq!(parse_session_id(&hex_u64(value)).unwrap(), value);
        assert!(parse_session_id("not-hex").is_err());
        assert_ne!(random_nonzero_u64(), 0);
    }

    #[test]
    fn json_line_roundtrip_via_duplex_stream() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut a, mut b) = tokio::io::duplex(256);
            let msg = ClientMsg::PunchResult { ok: true };
            write_json_line(&mut a, &msg).await.unwrap();
            let line = read_json_line(&mut b).await.unwrap();
            let decoded: ClientMsg = serde_json::from_str(&line).unwrap();
            assert_eq!(decoded, msg);
        });
    }
}
