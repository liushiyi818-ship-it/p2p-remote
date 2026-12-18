//! SFTP v3 客户端（基于 SSH `sftp` 子系统，draft-ietf-secsh-filexfer-02）。
//!
//! 面向 Flutter 文件浏览/上传下载与 CLI 联调提供最小完整文件操作集：
//! 目录列举、属性查询、文件读写、创建/删除文件与目录。

use pr_core::{CoreError, Result};
use russh::client;
use russh::{Channel, ChannelMsg};
use serde::{Deserialize, Serialize};

use crate::SftpEntry;

const SSH_FXP_INIT: u8 = 1;
const SSH_FXP_VERSION: u8 = 2;
const SSH_FXP_OPEN: u8 = 3;
const SSH_FXP_CLOSE: u8 = 4;
const SSH_FXP_READ: u8 = 5;
const SSH_FXP_WRITE: u8 = 6;
const SSH_FXP_OPENDIR: u8 = 11;
const SSH_FXP_READDIR: u8 = 12;
const SSH_FXP_REMOVE: u8 = 13;
const SSH_FXP_MKDIR: u8 = 14;
const SSH_FXP_RMDIR: u8 = 15;
const SSH_FXP_REALPATH: u8 = 16;
const SSH_FXP_STAT: u8 = 17;
const SSH_FXP_STATUS: u8 = 101;
const SSH_FXP_HANDLE: u8 = 102;
const SSH_FXP_DATA: u8 = 103;
const SSH_FXP_NAME: u8 = 104;
const SSH_FXP_ATTRS: u8 = 105;

const SSH_FX_OK: u32 = 0;
const SSH_FX_EOF: u32 = 1;

const SSH_FXF_READ: u32 = 0x1;
const SSH_FXF_WRITE: u32 = 0x2;
const SSH_FXF_CREAT: u32 = 0x8;
const SSH_FXF_TRUNC: u32 = 0x10;

const SSH_FILEXFER_ATTR_SIZE: u32 = 0x1;
const SSH_FILEXFER_ATTR_UIDGID: u32 = 0x2;
const SSH_FILEXFER_ATTR_PERMISSIONS: u32 = 0x4;
const SSH_FILEXFER_ATTR_ACMODTIME: u32 = 0x8;
const SSH_FILEXFER_ATTR_EXTENDED: u32 = 0x10;

const SFTP_VERSION: u32 = 3;
const MAX_PACKET_LEN: usize = 4 * 1024 * 1024;
const IO_CHUNK_LEN: u32 = 32 * 1024;

/// SFTP 文件/目录属性（对应 v3 `ATTRS` 结构）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SftpFileAttrs {
    pub size_bytes: u64,
    pub is_dir: bool,
    pub permissions: Option<u32>,
    pub modified_unix: Option<u32>,
}

/// 已启动 `sftp` 子系统的客户端（请求按顺序串行复用同一通道）。
pub struct SftpClient {
    channel: Channel<client::Msg>,
    recv_buf: Vec<u8>,
    next_id: u32,
}

impl SftpClient {
    pub(crate) async fn open(channel: Channel<client::Msg>) -> Result<Self> {
        let mut client = Self {
            channel,
            recv_buf: Vec::new(),
            next_id: 0,
        };
        client.exchange_version().await?;
        Ok(client)
    }

    async fn exchange_version(&mut self) -> Result<()> {
        let mut payload = Vec::with_capacity(5);
        payload.push(SSH_FXP_INIT);
        put_u32(&mut payload, SFTP_VERSION);
        self.send_payload(&payload).await?;

        let packet = self.read_packet().await?;
        let mut r = Reader::new(&packet);
        let kind = r.u8()?;
        if kind != SSH_FXP_VERSION {
            return Err(CoreError::Protocol(format!(
                "unexpected SFTP packet type {kind} during version exchange"
            )));
        }
        let version = r.u32()?;
        if version != SFTP_VERSION {
            return Err(CoreError::Protocol(format!(
                "unsupported SFTP version {version}, expected {SFTP_VERSION}"
            )));
        }
        while r.remaining() > 0 {
            let _name = r.string()?;
            let _data = r.string()?;
        }
        Ok(())
    }

    /// 将远端路径规范化为绝对路径（`SSH_FXP_REALPATH`）。
    pub async fn canonicalize(&mut self, path: &str) -> Result<String> {
        let id = self
            .send_request(SSH_FXP_REALPATH, |p| put_string(p, path.as_bytes()))
            .await?;
        let (kind, body) = self.read_response(id).await?;
        if kind == SSH_FXP_STATUS {
            return Err(parse_status_body(&body)?.into_error());
        }
        let names = parse_name_body(kind, &body)?;
        names
            .into_iter()
            .next()
            .map(|(name, _attrs)| name)
            .ok_or_else(|| CoreError::Protocol("SFTP REALPATH returned no names".into()))
    }

    /// 查询远端文件或目录属性（`SSH_FXP_STAT`）。
    pub async fn stat(&mut self, path: &str) -> Result<SftpFileAttrs> {
        let id = self
            .send_request(SSH_FXP_STAT, |p| put_string(p, path.as_bytes()))
            .await?;
        let (kind, body) = self.read_response(id).await?;
        if kind == SSH_FXP_STATUS {
            return Err(parse_status_body(&body)?.into_error());
        }
        parse_attrs_body(kind, &body)
    }

    /// 列举目录内容（跳过 `.` 与 `..`）。
    pub async fn list_dir(&mut self, path: &str) -> Result<Vec<SftpEntry>> {
        let id = self
            .send_request(SSH_FXP_OPENDIR, |p| put_string(p, path.as_bytes()))
            .await?;
        let (kind, body) = self.read_response(id).await?;
        if kind == SSH_FXP_STATUS {
            return Err(parse_status_body(&body)?.into_error());
        }
        let handle = parse_handle_body(kind, &body)?;

        let mut entries = Vec::new();
        let list_result = async {
            loop {
                let id = self
                    .send_request(SSH_FXP_READDIR, |p| put_string(p, &handle))
                    .await?;
                let (kind, body) = self.read_response(id).await?;
                if kind == SSH_FXP_STATUS {
                    let status = parse_status_body(&body)?;
                    if status.code == SSH_FX_EOF {
                        return Ok(());
                    }
                    return Err(status.into_error());
                }
                let names = parse_name_body(kind, &body)?;
                if names.is_empty() {
                    return Ok(());
                }
                for (name, attrs) in names {
                    if name == "." || name == ".." {
                        continue;
                    }
                    entries.push(SftpEntry {
                        name,
                        is_dir: attrs.is_dir,
                        size_bytes: attrs.size_bytes,
                    });
                }
            }
        }
        .await;
        let close_result = self.close_handle(&handle).await;
        list_result?;
        close_result?;
        Ok(entries)
    }

    /// 读取远端文件全部内容。
    pub async fn read_file(&mut self, path: &str) -> Result<Vec<u8>> {
        let handle = self.open_path(path, SSH_FXF_READ).await?;
        let mut out = Vec::new();
        let read_result = async {
            loop {
                let offset = out.len() as u64;
                let id = self
                    .send_request(SSH_FXP_READ, |p| {
                        put_string(p, &handle);
                        put_u64(p, offset);
                        put_u32(p, IO_CHUNK_LEN);
                    })
                    .await?;
                let (kind, body) = self.read_response(id).await?;
                if kind == SSH_FXP_STATUS {
                    let status = parse_status_body(&body)?;
                    if status.code == SSH_FX_EOF {
                        return Ok(());
                    }
                    return Err(status.into_error());
                }
                let data = parse_data_body(kind, &body)?;
                if data.is_empty() {
                    return Ok(());
                }
                out.extend_from_slice(&data);
            }
        }
        .await;
        let close_result = self.close_handle(&handle).await;
        read_result?;
        close_result?;
        Ok(out)
    }

    /// 写入/覆盖远端文件内容（必要时创建）。
    pub async fn write_file(&mut self, path: &str, data: &[u8]) -> Result<()> {
        let handle = self
            .open_path(path, SSH_FXF_WRITE | SSH_FXF_CREAT | SSH_FXF_TRUNC)
            .await?;
        let write_result: Result<()> = async {
            let mut offset = 0u64;
            for chunk in data.chunks(IO_CHUNK_LEN as usize) {
                let chunk_offset = offset;
                let id = self
                    .send_request(SSH_FXP_WRITE, |p| {
                        put_string(p, &handle);
                        put_u64(p, chunk_offset);
                        put_string(p, chunk);
                    })
                    .await?;
                let (kind, body) = self.read_response(id).await?;
                ensure_status_ok(kind, &body)?;
                offset += chunk.len() as u64;
            }
            Ok(())
        }
        .await;
        let close_result = self.close_handle(&handle).await;
        write_result?;
        close_result?;
        Ok(())
    }

    /// 创建目录（`SSH_FXP_MKDIR`）。
    pub async fn create_dir(&mut self, path: &str) -> Result<()> {
        let id = self
            .send_request(SSH_FXP_MKDIR, |p| {
                put_string(p, path.as_bytes());
                put_u32(p, 0);
            })
            .await?;
        let (kind, body) = self.read_response(id).await?;
        ensure_status_ok(kind, &body)
    }

    /// 删除文件（`SSH_FXP_REMOVE`）。
    pub async fn remove_file(&mut self, path: &str) -> Result<()> {
        let id = self
            .send_request(SSH_FXP_REMOVE, |p| put_string(p, path.as_bytes()))
            .await?;
        let (kind, body) = self.read_response(id).await?;
        ensure_status_ok(kind, &body)
    }

    /// 删除空目录（`SSH_FXP_RMDIR`）。
    pub async fn remove_dir(&mut self, path: &str) -> Result<()> {
        let id = self
            .send_request(SSH_FXP_RMDIR, |p| put_string(p, path.as_bytes()))
            .await?;
        let (kind, body) = self.read_response(id).await?;
        ensure_status_ok(kind, &body)
    }

    /// 关闭 SFTP 子系统通道。
    pub async fn close(self) -> Result<()> {
        self.channel.eof().await.map_err(ssh_err)?;
        self.channel.close().await.map_err(ssh_err)?;
        Ok(())
    }

    async fn open_path(&mut self, path: &str, pflags: u32) -> Result<Vec<u8>> {
        let id = self
            .send_request(SSH_FXP_OPEN, |p| {
                put_string(p, path.as_bytes());
                put_u32(p, pflags);
                put_u32(p, 0);
            })
            .await?;
        let (kind, body) = self.read_response(id).await?;
        if kind == SSH_FXP_STATUS {
            return Err(parse_status_body(&body)?.into_error());
        }
        parse_handle_body(kind, &body)
    }

    async fn close_handle(&mut self, handle: &[u8]) -> Result<()> {
        let id = self
            .send_request(SSH_FXP_CLOSE, |p| put_string(p, handle))
            .await?;
        let (kind, body) = self.read_response(id).await?;
        ensure_status_ok(kind, &body)
    }

    fn alloc_id(&mut self) -> u32 {
        self.next_id = self.next_id.wrapping_add(1);
        if self.next_id == 0 {
            self.next_id = 1;
        }
        self.next_id
    }

    async fn send_request(
        &mut self,
        kind: u8,
        write_fields: impl FnOnce(&mut Vec<u8>),
    ) -> Result<u32> {
        let id = self.alloc_id();
        let mut payload = Vec::with_capacity(64);
        payload.push(kind);
        put_u32(&mut payload, id);
        write_fields(&mut payload);
        self.send_payload(&payload).await?;
        Ok(id)
    }

    async fn send_payload(&self, payload: &[u8]) -> Result<()> {
        let Ok(len) = u32::try_from(payload.len()) else {
            return Err(CoreError::Protocol("SFTP packet too large".into()));
        };
        let mut frame = Vec::with_capacity(payload.len() + 4);
        put_u32(&mut frame, len);
        frame.extend_from_slice(payload);
        self.channel.data_bytes(frame).await.map_err(ssh_err)?;
        Ok(())
    }

    async fn read_response(&mut self, expected_id: u32) -> Result<(u8, Vec<u8>)> {
        let packet = self.read_packet().await?;
        let mut r = Reader::new(&packet);
        let kind = r.u8()?;
        let id = r.u32()?;
        if id != expected_id {
            return Err(CoreError::Protocol(format!(
                "SFTP response id {id} does not match request id {expected_id}"
            )));
        }
        Ok((kind, packet[r.pos..].to_vec()))
    }

    async fn read_packet(&mut self) -> Result<Vec<u8>> {
        loop {
            if self.recv_buf.len() >= 4 {
                let len = u32::from_be_bytes([
                    self.recv_buf[0],
                    self.recv_buf[1],
                    self.recv_buf[2],
                    self.recv_buf[3],
                ]) as usize;
                if len == 0 || len > MAX_PACKET_LEN {
                    return Err(CoreError::Protocol(format!(
                        "invalid SFTP packet length: {len}"
                    )));
                }
                if self.recv_buf.len() >= len + 4 {
                    let payload = self.recv_buf[4..4 + len].to_vec();
                    self.recv_buf.drain(..4 + len);
                    return Ok(payload);
                }
            }
            let Some(msg) = self.channel.wait().await else {
                return Err(CoreError::Protocol(
                    "SFTP channel closed unexpectedly".into(),
                ));
            };
            match msg {
                ChannelMsg::Data { data } => self.recv_buf.extend_from_slice(&data),
                ChannelMsg::ExtendedData { .. } => {}
                ChannelMsg::Failure => {
                    return Err(CoreError::Protocol(
                        "SFTP subsystem request was rejected".into(),
                    ));
                }
                ChannelMsg::Eof | ChannelMsg::Close => {
                    return Err(CoreError::Protocol(
                        "SFTP channel closed while awaiting response".into(),
                    ));
                }
                _ => {}
            }
        }
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn u8(&mut self) -> Result<u8> {
        if self.remaining() < 1 {
            return Err(CoreError::Protocol("truncated SFTP packet (u8)".into()));
        }
        let value = self.buf[self.pos];
        self.pos += 1;
        Ok(value)
    }

    fn u32(&mut self) -> Result<u32> {
        if self.remaining() < 4 {
            return Err(CoreError::Protocol("truncated SFTP packet (u32)".into()));
        }
        let data = &self.buf[self.pos..self.pos + 4];
        self.pos += 4;
        Ok(u32::from_be_bytes([data[0], data[1], data[2], data[3]]))
    }

    fn u64(&mut self) -> Result<u64> {
        if self.remaining() < 8 {
            return Err(CoreError::Protocol("truncated SFTP packet (u64)".into()));
        }
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&self.buf[self.pos..self.pos + 8]);
        self.pos += 8;
        Ok(u64::from_be_bytes(bytes))
    }

    fn string(&mut self) -> Result<&'a [u8]> {
        let len = self.u32()? as usize;
        if self.remaining() < len {
            return Err(CoreError::Protocol(format!(
                "truncated SFTP packet (string len {len}, remaining {})",
                self.remaining()
            )));
        }
        let data = &self.buf[self.pos..self.pos + len];
        self.pos += len;
        Ok(data)
    }
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn put_string(out: &mut Vec<u8>, data: &[u8]) {
    put_u32(out, data.len() as u32);
    out.extend_from_slice(data);
}

struct SftpStatus {
    code: u32,
    message: String,
}

impl SftpStatus {
    fn into_error(self) -> CoreError {
        let detail = if self.message.is_empty() {
            "unknown error".to_string()
        } else {
            self.message
        };
        CoreError::Protocol(format!("SFTP error {}: {detail}", self.code))
    }
}

fn parse_status_body(body: &[u8]) -> Result<SftpStatus> {
    let mut r = Reader::new(body);
    let code = r.u32()?;
    let message = if r.remaining() >= 4 {
        String::from_utf8_lossy(r.string()?).into_owned()
    } else {
        String::new()
    };
    if r.remaining() >= 4 {
        let _lang = r.string()?;
    }
    Ok(SftpStatus { code, message })
}

fn ensure_status_ok(kind: u8, body: &[u8]) -> Result<()> {
    if kind != SSH_FXP_STATUS {
        return Err(CoreError::Protocol(format!(
            "expected SFTP STATUS (101), got packet type {kind}"
        )));
    }
    let status = parse_status_body(body)?;
    if status.code == SSH_FX_OK {
        Ok(())
    } else {
        Err(status.into_error())
    }
}

fn parse_handle_body(kind: u8, body: &[u8]) -> Result<Vec<u8>> {
    if kind != SSH_FXP_HANDLE {
        return Err(CoreError::Protocol(format!(
            "expected SFTP HANDLE (102), got packet type {kind}"
        )));
    }
    let mut r = Reader::new(body);
    Ok(r.string()?.to_vec())
}

fn parse_data_body(kind: u8, body: &[u8]) -> Result<Vec<u8>> {
    if kind != SSH_FXP_DATA {
        return Err(CoreError::Protocol(format!(
            "expected SFTP DATA (103), got packet type {kind}"
        )));
    }
    let mut r = Reader::new(body);
    Ok(r.string()?.to_vec())
}

fn parse_attrs_body(kind: u8, body: &[u8]) -> Result<SftpFileAttrs> {
    if kind != SSH_FXP_ATTRS {
        return Err(CoreError::Protocol(format!(
            "expected SFTP ATTRS (105), got packet type {kind}"
        )));
    }
    let mut r = Reader::new(body);
    parse_attrs(&mut r)
}

fn parse_name_body(kind: u8, body: &[u8]) -> Result<Vec<(String, SftpFileAttrs)>> {
    if kind != SSH_FXP_NAME {
        return Err(CoreError::Protocol(format!(
            "expected SFTP NAME (104), got packet type {kind}"
        )));
    }
    let mut r = Reader::new(body);
    let count = r.u32()? as usize;
    if count > 100_000 {
        return Err(CoreError::Protocol(format!(
            "SFTP NAME entry count too large: {count}"
        )));
    }
    let mut out = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let name = String::from_utf8_lossy(r.string()?).into_owned();
        let _longname = r.string()?;
        let attrs = parse_attrs(&mut r)?;
        out.push((name, attrs));
    }
    Ok(out)
}

fn parse_attrs(r: &mut Reader<'_>) -> Result<SftpFileAttrs> {
    let flags = r.u32()?;
    let mut attrs = SftpFileAttrs {
        size_bytes: 0,
        is_dir: false,
        permissions: None,
        modified_unix: None,
    };
    if flags & SSH_FILEXFER_ATTR_SIZE != 0 {
        attrs.size_bytes = r.u64()?;
    }
    if flags & SSH_FILEXFER_ATTR_UIDGID != 0 {
        let _uid = r.u32()?;
        let _gid = r.u32()?;
    }
    if flags & SSH_FILEXFER_ATTR_PERMISSIONS != 0 {
        let permissions = r.u32()?;
        attrs.permissions = Some(permissions);
        attrs.is_dir = (permissions & 0o170000) == 0o040000;
    }
    if flags & SSH_FILEXFER_ATTR_ACMODTIME != 0 {
        let _atime = r.u32()?;
        attrs.modified_unix = Some(r.u32()?);
    }
    if flags & SSH_FILEXFER_ATTR_EXTENDED != 0 {
        let count = r.u32()?;
        if count > 1024 {
            return Err(CoreError::Protocol(format!(
                "SFTP extended attribute count too large: {count}"
            )));
        }
        for _ in 0..count {
            let _attr_type = r.string()?;
            let _attr_data = r.string()?;
        }
    }
    Ok(attrs)
}

fn ssh_err(err: russh::Error) -> CoreError {
    CoreError::Protocol(format!("SFTP SSH error: {err}"))
}
