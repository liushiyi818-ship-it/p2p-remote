//! 标准 VNC（RFB 3.8）协议（M2-2）。
//!
//! 支持目标：VNC auth、VeNCrypt/TLS、RSA-AES、Tight / ZRLE（兼容 wayvnc / TigerVNC / RealVNC）。
//! 本模块实现完整的 RFB 3.8 握手、初始化及常用客户端/服务端消息编解码。

pub mod client;
pub mod framebuffer;
pub mod rsa_aes;
pub mod tight;
pub mod vencrypt;
pub mod zrle;

pub use client::{VncAuthConfig, VncClient, VncClientTransport, VncTcpClient};
pub use framebuffer::Framebuffer;
pub use rsa_aes::{
    read_rsa_aes_server_key, RsaAesParams, RsaAesServerKey, VncRsaAesStream, VncRsaAesTransport,
};
pub use tight::TightDecoderState;
pub use vencrypt::{
    authenticate_vencrypt, certificate_sha256, negotiate_vencrypt, probe_vencrypt_tls_certificate,
    upgrade_vencrypt_tls, vnc_auth_exchange, vnc_auth_response, VncCredentials,
    VncProbedCertificate, VncTlsConfig, VncTlsStream, VncTlsTrust, VncTransport,
    VncVeNCryptSubtype,
};
pub use zrle::{CpixelCodec, ZrleDecoderState};

use pr_core::{CoreError, InputEvent, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const RFB_VERSION_3_8: &[u8; 12] = b"RFB 003.008\n";
pub const DEFAULT_VNC_PORT: u16 = 5900;

// RFB 客户端到服务端消息类型
pub const MSG_SET_PIXEL_FORMAT: u8 = 0;
pub const MSG_SET_ENCODINGS: u8 = 2;
pub const MSG_FRAMEBUFFER_UPDATE_REQUEST: u8 = 3;
pub const MSG_KEY_EVENT: u8 = 4;
pub const MSG_POINTER_EVENT: u8 = 5;
pub const MSG_CLIENT_CUT_TEXT: u8 = 6;

// RFB 服务端到客户端消息类型
pub const MSG_FRAMEBUFFER_UPDATE: u8 = 0;
pub const MSG_SET_COLOUR_MAP_ENTRIES: u8 = 1;
pub const MSG_BELL: u8 = 2;
pub const MSG_SERVER_CUT_TEXT: u8 = 3;

/// VNC 认证类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VncSecurityType {
    None = 1,
    VncAuth = 2,
    RsaAes = 5,
    RsaAesNoEncrypt = 6,
    VeNCrypt = 19,
    RsaAes256 = 129,
    RsaAes256NoEncrypt = 130,
}

/// VNC 像素编码优先级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(i32)]
pub enum VncEncoding {
    Raw = 0,
    CopyRect = 1,
    Tight = 7,
    Zrle = 16,
    /// Tight JPEG 质量等级伪编码（-23 最高，-32 最低）；客户端声明后服务端才会发送 Tight JPEG。
    JpegQualityHigh = -23,
    DesktopSize = -223,
}

/// RFB 16 字节像素格式描述。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelFormat {
    pub bits_per_pixel: u8,
    pub depth: u8,
    pub big_endian: bool,
    pub true_color: bool,
    pub red_max: u16,
    pub green_max: u16,
    pub blue_max: u16,
    pub red_shift: u8,
    pub green_shift: u8,
    pub blue_shift: u8,
}

impl PixelFormat {
    /// 32bpp True-Color RGBX（小端），适配 Flutter / 现代 GPU 上传。
    pub const fn rgba32_le() -> Self {
        Self {
            bits_per_pixel: 32,
            depth: 24,
            big_endian: false,
            true_color: true,
            red_max: 255,
            green_max: 255,
            blue_max: 255,
            red_shift: 16,
            green_shift: 8,
            blue_shift: 0,
        }
    }

    pub fn to_bytes(&self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[0] = self.bits_per_pixel;
        out[1] = self.depth;
        out[2] = u8::from(self.big_endian);
        out[3] = u8::from(self.true_color);
        out[4..6].copy_from_slice(&self.red_max.to_be_bytes());
        out[6..8].copy_from_slice(&self.green_max.to_be_bytes());
        out[8..10].copy_from_slice(&self.blue_max.to_be_bytes());
        out[10] = self.red_shift;
        out[11] = self.green_shift;
        out[12] = self.blue_shift;
        out
    }

    pub fn from_bytes(b: &[u8; 16]) -> Self {
        Self {
            bits_per_pixel: b[0],
            depth: b[1],
            big_endian: b[2] != 0,
            true_color: b[3] != 0,
            red_max: u16::from_be_bytes([b[4], b[5]]),
            green_max: u16::from_be_bytes([b[6], b[7]]),
            blue_max: u16::from_be_bytes([b[8], b[9]]),
            red_shift: b[10],
            green_shift: b[11],
            blue_shift: b[12],
        }
    }
}

/// `FramebufferUpdate` 中的单个矩形头（12 字节）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RectangleHeader {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub encoding: i32,
}

/// VNC 连接配置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VncConfig {
    pub host: String,
    pub port: u16,
    pub preferred_security: Vec<VncSecurityType>,
    #[serde(default = "default_vencrypt_subtypes")]
    pub preferred_vencrypt_subtypes: Vec<VncVeNCryptSubtype>,
    pub preferred_encodings: Vec<VncEncoding>,
    pub shared_session: bool,
}

fn default_vencrypt_subtypes() -> Vec<VncVeNCryptSubtype> {
    vec![
        VncVeNCryptSubtype::X509Vnc,
        VncVeNCryptSubtype::X509Plain,
        VncVeNCryptSubtype::X509None,
    ]
}

impl VncConfig {
    pub fn lan_default(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            port: DEFAULT_VNC_PORT,
            preferred_security: vec![
                VncSecurityType::VeNCrypt,
                VncSecurityType::RsaAes256,
                VncSecurityType::RsaAes,
                VncSecurityType::RsaAes256NoEncrypt,
                VncSecurityType::RsaAesNoEncrypt,
                VncSecurityType::VncAuth,
                VncSecurityType::None,
            ],
            preferred_vencrypt_subtypes: default_vencrypt_subtypes(),
            preferred_encodings: vec![
                VncEncoding::Tight,
                VncEncoding::JpegQualityHigh,
                VncEncoding::Zrle,
                VncEncoding::CopyRect,
                VncEncoding::Raw,
                VncEncoding::DesktopSize,
            ],
            shared_session: true,
        }
    }
}

/// RFB 3.8 `ServerInit` 关键信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VncServerInit {
    pub width: u16,
    pub height: u16,
    pub pixel_format: PixelFormat,
    pub name: String,
}

/// 从服务端提供的安全类型字节列表中选择最安全的支持项。
pub fn select_vnc_security(
    offered: &[u8],
    preferred: &[VncSecurityType],
) -> Result<VncSecurityType> {
    for &p in preferred {
        if offered.contains(&(p as u8)) {
            return Ok(p);
        }
    }
    Err(CoreError::Protocol(format!(
        "no supported VNC security type in {offered:?}"
    )))
}

/// 编码 `SetPixelFormat` 客户端消息（20 字节）。
pub fn encode_set_pixel_format(pf: PixelFormat) -> [u8; 20] {
    let mut out = [0u8; 20];
    out[0] = MSG_SET_PIXEL_FORMAT;
    out[4..20].copy_from_slice(&pf.to_bytes());
    out
}

/// 编码 `SetEncodings` 客户端消息。
pub fn encode_set_encodings(encodings: &[VncEncoding]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + encodings.len() * 4);
    out.push(MSG_SET_ENCODINGS);
    out.push(0);
    out.extend_from_slice(&(encodings.len() as u16).to_be_bytes());
    for &enc in encodings {
        out.extend_from_slice(&(enc as i32).to_be_bytes());
    }
    out
}

/// 编码 `FramebufferUpdateRequest` 客户端消息（10 字节）。
pub fn encode_framebuffer_update_request(
    incremental: bool,
    x: u16,
    y: u16,
    width: u16,
    height: u16,
) -> [u8; 10] {
    let mut out = [0u8; 10];
    out[0] = MSG_FRAMEBUFFER_UPDATE_REQUEST;
    out[1] = u8::from(incremental);
    out[2..4].copy_from_slice(&x.to_be_bytes());
    out[4..6].copy_from_slice(&y.to_be_bytes());
    out[6..8].copy_from_slice(&width.to_be_bytes());
    out[8..10].copy_from_slice(&height.to_be_bytes());
    out
}

/// 编码 `KeyEvent` 客户端消息（8 字节）。
pub fn encode_key_event(keysym: u32, pressed: bool) -> [u8; 8] {
    let mut out = [0u8; 8];
    out[0] = MSG_KEY_EVENT;
    out[1] = u8::from(pressed);
    out[4..8].copy_from_slice(&keysym.to_be_bytes());
    out
}

/// 编码 `PointerEvent` 客户端消息（6 字节）。
pub fn encode_pointer_event(button_mask: u8, x: u16, y: u16) -> [u8; 6] {
    let mut out = [0u8; 6];
    out[0] = MSG_POINTER_EVENT;
    out[1] = button_mask;
    out[2..4].copy_from_slice(&x.to_be_bytes());
    out[4..6].copy_from_slice(&y.to_be_bytes());
    out
}

/// 将统一 `InputEvent` 编码为 RFB 报文（供跨协议输入分发使用）。
pub fn encode_input_event(event: &InputEvent) -> Vec<u8> {
    match *event {
        InputEvent::PointerMove { x, y } => {
            encode_pointer_event(0, x.max(0) as u16, y.max(0) as u16).to_vec()
        }
        InputEvent::PointerButton {
            button,
            pressed,
            x,
            y,
        } => {
            let mask = if pressed {
                1u8.checked_shl(button as u32).unwrap_or(0)
            } else {
                0
            };
            encode_pointer_event(mask, x.max(0) as u16, y.max(0) as u16).to_vec()
        }
        InputEvent::Scroll { dy, .. } => {
            // RFB 标准滚轮映射：button 4 = 上滚，button 5 = 下滚
            let mask = if dy < 0 { 1 << 3 } else { 1 << 4 };
            encode_pointer_event(mask, 0, 0).to_vec()
        }
        InputEvent::Key {
            keysym, pressed, ..
        } => encode_key_event(keysym, pressed).to_vec(),
    }
}

/// 编码 `ClientCutText` 剪贴板文本消息（RFB 规范使用 Latin-1 / 字节透传）。
pub fn encode_client_cut_text(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(8 + bytes.len());
    out.push(MSG_CLIENT_CUT_TEXT);
    out.extend_from_slice(&[0u8; 3]);
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
    out
}

/// 读取 `FramebufferUpdate` 矩形数量（在已读消息类型字节 `0` 之后调用）。
pub async fn read_framebuffer_update_rect_count<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<u16> {
    let _padding = reader.read_u8().await?;
    Ok(reader.read_u16().await?)
}

/// 读取单个 `RectangleHeader`（12 字节）。
pub async fn read_rectangle_header<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<RectangleHeader> {
    let x = reader.read_u16().await?;
    let y = reader.read_u16().await?;
    let width = reader.read_u16().await?;
    let height = reader.read_u16().await?;
    let encoding = reader.read_i32().await?;
    Ok(RectangleHeader {
        x,
        y,
        width,
        height,
        encoding,
    })
}

/// 读取并丢弃 `SetColourMapEntries` 载荷（在已读消息类型字节 `1` 之后调用）。
///
/// 客户端始终请求 `PixelFormat::rgba32_le()` 真彩色，因此该消息不需要保留；
/// 返回 `(first_colour, num_colours)` 以便测试或诊断。
pub async fn read_set_colour_map_entries<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<(u16, u16)> {
    let _padding = reader.read_u8().await?;
    let first_colour = reader.read_u16().await?;
    let num_colours = reader.read_u16().await?;
    let mut entries = vec![0u8; num_colours as usize * 6];
    reader.read_exact(&mut entries).await?;
    Ok((first_colour, num_colours))
}

/// 读取 `ServerCutText` 剪贴板文本载荷（在已读消息类型字节 `3` 之后调用）。
pub async fn read_server_cut_text<R: AsyncRead + Unpin>(reader: &mut R) -> Result<String> {
    let mut pad = [0u8; 3];
    reader.read_exact(&mut pad).await?;
    let len = reader.read_u32().await? as usize;
    if len > 1024 * 1024 {
        return Err(CoreError::Protocol(format!(
            "VNC ServerCutText too large: {len}"
        )));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// 跨矩形持久化的 VNC 矩形解码状态：Tight 4 条 zlib 流 + ZRLE 单条 zlib 流，以及协商像素格式对应的 TPIXEL 编解码器。
#[derive(Debug)]
pub struct VncDecoderState {
    tight: TightDecoderState,
    zrle: ZrleDecoderState,
    tpixel: tight::TpixelCodec,
}

impl VncDecoderState {
    /// 按协商像素格式创建解码状态（Tight TPIXEL 与 ZRLE CPIXEL 均依据该格式解析）。
    pub fn new(pixel_format: PixelFormat) -> Result<Self> {
        Ok(Self {
            tight: TightDecoderState::new(),
            zrle: ZrleDecoderState::new(pixel_format)?,
            tpixel: tight::TpixelCodec::new(pixel_format)?,
        })
    }
}

impl Default for VncDecoderState {
    fn default() -> Self {
        Self::new(PixelFormat::rgba32_le())
            .expect("PixelFormat::rgba32_le is a valid true-color format")
    }
}

/// 读取并应用一条 `FramebufferUpdate` 矩形到 `Framebuffer`（支持 `Raw`、`CopyRect`、`Tight Fill/Basic`、`ZRLE`、`DesktopSize`）。
pub async fn apply_next_rectangle<R: AsyncRead + Unpin>(
    reader: &mut R,
    fb: &mut Framebuffer,
) -> Result<RectangleHeader> {
    let mut state = VncDecoderState::default();
    apply_next_rectangle_with_state(reader, fb, &mut state).await
}

/// 读取并应用一条 `FramebufferUpdate` 矩形，复用持久化的 `TightDecoderState`（4 条 zlib 流）。
pub async fn apply_next_rectangle_with_tight<R: AsyncRead + Unpin>(
    reader: &mut R,
    fb: &mut Framebuffer,
    tight_state: &mut tight::TightDecoderState,
) -> Result<RectangleHeader> {
    let format = PixelFormat::rgba32_le();
    let mut zrle_state = zrle::ZrleDecoderState::new(format)?;
    let tpixel = tight::TpixelCodec::new(format)?;
    apply_next_rectangle_inner(reader, fb, tight_state, &mut zrle_state, &tpixel).await
}

/// 读取并应用一条 `FramebufferUpdate` 矩形，复用 `VncDecoderState` 中的 Tight / ZRLE 持久化 zlib 流。
pub async fn apply_next_rectangle_with_state<R: AsyncRead + Unpin>(
    reader: &mut R,
    fb: &mut Framebuffer,
    state: &mut VncDecoderState,
) -> Result<RectangleHeader> {
    apply_next_rectangle_inner(reader, fb, &mut state.tight, &mut state.zrle, &state.tpixel).await
}

async fn apply_next_rectangle_inner<R: AsyncRead + Unpin>(
    reader: &mut R,
    fb: &mut Framebuffer,
    tight_state: &mut tight::TightDecoderState,
    zrle_state: &mut zrle::ZrleDecoderState,
    tpixel: &tight::TpixelCodec,
) -> Result<RectangleHeader> {
    let rect = read_rectangle_header(reader).await?;
    if rect.encoding == VncEncoding::Raw as i32 {
        let len = (rect.width as usize) * (rect.height as usize) * 4;
        let mut data = vec![0u8; len];
        reader.read_exact(&mut data).await?;
        fb.apply_raw_rect(rect, &data)?;
    } else if rect.encoding == VncEncoding::CopyRect as i32 {
        let src_x = reader.read_u16().await?;
        let src_y = reader.read_u16().await?;
        fb.apply_copy_rect(rect, src_x, src_y)?;
    } else if rect.encoding == VncEncoding::Tight as i32 {
        let control = reader.read_u8().await?;
        let (reset_mask, sub) = tight::parse_tight_control(control)?;
        // 规范要求：控制字节低 4 位的 zlib 流重置掩码对所有子编码生效（Fill/Basic/JPEG 均需重置）。
        tight_state.apply_reset_mask(reset_mask);
        match sub {
            tight::TightSubEncoding::Fill => {
                let mut px = [0u8; 4];
                let raw = &mut px[..tpixel.tpixel_len()];
                reader.read_exact(raw).await?;
                fb.fill_rect(rect, tpixel.decode_rgba(raw))?;
            }
            tight::TightSubEncoding::Basic {
                stream_id,
                explicit_filter,
            } => {
                let filter = tight::read_tight_filter(reader, explicit_filter, tpixel).await?;
                let expected_len =
                    filter.uncompressed_len(tpixel.tpixel_len(), rect.width, rect.height);
                let raw = if expected_len < 12 {
                    let mut buf = vec![0u8; expected_len];
                    reader.read_exact(&mut buf).await?;
                    buf
                } else {
                    let comp_len = tight::read_compact_length(reader).await?;
                    let mut comp = vec![0u8; comp_len];
                    reader.read_exact(&mut comp).await?;
                    tight_state.decompress(stream_id, 0, &comp, expected_len)?
                };
                let rgba = tight::decode_tight_basic_to_rgba(
                    &filter,
                    tpixel,
                    rect.width,
                    rect.height,
                    &raw,
                )?;
                fb.apply_raw_rect(rect, &rgba)?;
            }
            tight::TightSubEncoding::Jpeg => {
                let comp_len = tight::read_compact_length(reader).await?;
                let mut jpeg = vec![0u8; comp_len];
                reader.read_exact(&mut jpeg).await?;
                let rgba = tight::decode_tight_jpeg(&jpeg, rect.width, rect.height)?;
                fb.apply_raw_rect(rect, &rgba)?;
            }
        }
    } else if rect.encoding == VncEncoding::Zrle as i32 {
        let len = reader.read_u32().await? as usize;
        if len > zrle::MAX_ZRLE_COMPRESSED_LEN {
            return Err(CoreError::Protocol(format!(
                "ZRLE rectangle payload too large: {len} bytes"
            )));
        }
        let mut comp = vec![0u8; len];
        reader.read_exact(&mut comp).await?;
        let rgba = zrle_state.decode_rect(rect.width, rect.height, &comp)?;
        fb.apply_raw_rect(rect, &rgba)?;
    } else if rect.encoding == VncEncoding::DesktopSize as i32 {
        fb.resize(rect.width, rect.height);
    } else {
        return Err(CoreError::Unimplemented(
            "unsupported VNC rectangle encoding".to_owned(),
        ));
    }
    Ok(rect)
}

/// 执行标准 RFB 3.8 版本与安全类型握手。
pub async fn negotiate_rfb_3_8<S>(
    stream: &mut S,
    preferred: &[VncSecurityType],
) -> Result<VncSecurityType>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut ver = [0u8; 12];
    stream.read_exact(&mut ver).await?;
    if !ver.starts_with(b"RFB 003.") || ver[11] != b'\n' {
        return Err(CoreError::Protocol(format!(
            "invalid VNC RFB version: {:?}",
            String::from_utf8_lossy(&ver)
        )));
    }
    stream.write_all(RFB_VERSION_3_8).await?;
    stream.flush().await?;

    let count = stream.read_u8().await? as usize;
    if count == 0 {
        let len = stream.read_u32().await? as usize;
        let mut msg = vec![0u8; len.min(4096)];
        stream.read_exact(&mut msg).await?;
        return Err(CoreError::Protocol(format!(
            "VNC server rejected handshake: {}",
            String::from_utf8_lossy(&msg)
        )));
    }

    let mut offered = vec![0u8; count];
    stream.read_exact(&mut offered).await?;
    let selected = select_vnc_security(&offered, preferred)?;
    stream.write_u8(selected as u8).await?;
    stream.flush().await?;
    Ok(selected)
}

/// 读取 RFB 3.8 `SecurityResult`（0 = 成功，非 0 附带错误文本）。
pub async fn read_security_result<R: AsyncRead + Unpin>(reader: &mut R) -> Result<()> {
    let status = reader.read_u32().await?;
    if status == 0 {
        return Ok(());
    }
    let len = reader.read_u32().await? as usize;
    let mut msg = vec![0u8; len.min(4096)];
    reader.read_exact(&mut msg).await?;
    Err(CoreError::Protocol(format!(
        "VNC auth failed ({status}): {}",
        String::from_utf8_lossy(&msg)
    )))
}

/// 发送 `ClientInit` 并解析 `ServerInit`。
pub async fn exchange_init<S>(stream: &mut S, shared: bool) -> Result<VncServerInit>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    stream.write_u8(u8::from(shared)).await?;
    stream.flush().await?;

    let width = stream.read_u16().await?;
    let height = stream.read_u16().await?;
    let mut pf_bytes = [0u8; 16];
    stream.read_exact(&mut pf_bytes).await?;
    let name_len = stream.read_u32().await? as usize;
    if name_len > 4096 {
        return Err(CoreError::Protocol(format!(
            "VNC desktop name too long: {name_len}"
        )));
    }
    let mut name_buf = vec![0u8; name_len];
    stream.read_exact(&mut name_buf).await?;

    Ok(VncServerInit {
        width,
        height,
        pixel_format: PixelFormat::from_bytes(&pf_bytes),
        name: String::from_utf8_lossy(&name_buf).into_owned(),
    })
}

/// 解码器消息循环向调用方上报的 VNC 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VncEvent {
    /// 一个完整 `FramebufferUpdate` 已应用到帧缓冲（矩形依次给出，含 `DesktopSize`）。
    FramebufferUpdated {
        rectangles: Vec<RectangleHeader>,
    },
    Bell,
    ClipboardText(String),
}

impl VncEvent {
    pub fn is_framebuffer_update(&self) -> bool {
        matches!(self, Self::FramebufferUpdated { .. })
    }

    pub fn contains_desktop_size(&self) -> bool {
        matches!(
            self,
            Self::FramebufferUpdated { rectangles }
                if rectangles
                    .iter()
                    .any(|rect| rect.encoding == VncEncoding::DesktopSize as i32)
        )
    }
}

/// VNC 会话封装。
#[derive(Debug)]
pub struct VncSession {
    config: VncConfig,
    server_init: Option<VncServerInit>,
    framebuffer: Option<Framebuffer>,
    decoder: Option<VncDecoderState>,
}

impl VncSession {
    pub fn new(config: VncConfig) -> Self {
        Self {
            config,
            server_init: None,
            framebuffer: None,
            decoder: None,
        }
    }

    pub fn config(&self) -> &VncConfig {
        &self.config
    }

    pub fn server_init(&self) -> Option<&VncServerInit> {
        self.server_init.as_ref()
    }

    pub fn framebuffer(&self) -> Option<&Framebuffer> {
        self.framebuffer.as_ref()
    }

    pub(crate) async fn apply_server_init<S>(
        &mut self,
        stream: &mut S,
        init: VncServerInit,
    ) -> Result<VncServerInit>
    where
        S: AsyncWrite + Unpin,
    {
        let pf_msg = encode_set_pixel_format(PixelFormat::rgba32_le());
        stream.write_all(&pf_msg).await?;
        let enc_msg = encode_set_encodings(&self.config.preferred_encodings);
        stream.write_all(&enc_msg).await?;
        let req = encode_framebuffer_update_request(false, 0, 0, init.width, init.height);
        stream.write_all(&req).await?;
        stream.flush().await?;
        let decoder = VncDecoderState::new(PixelFormat::rgba32_le())?;
        let framebuffer = Framebuffer::new(init.width, init.height);
        self.server_init = Some(init.clone());
        self.framebuffer = Some(framebuffer);
        self.decoder = Some(decoder);
        Ok(init)
    }

    /// 在已有异步流上完成 `None` 安全类型的完整初始化并发送首选编码与首帧请求。
    pub async fn handshake_none<S>(&mut self, stream: &mut S) -> Result<VncServerInit>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let sec = negotiate_rfb_3_8(stream, &self.config.preferred_security).await?;
        if sec != VncSecurityType::None {
            return Err(CoreError::Unimplemented(
                "non-None VNC security handshake pending auth driver wiring".to_owned(),
            ));
        }
        read_security_result(stream).await?;
        let init = exchange_init(stream, self.config.shared_session).await?;
        self.apply_server_init(stream, init).await
    }

    /// 在已有异步流上完成标准 VNC 认证（RFB security type 2）与初始化。
    pub async fn handshake_vnc_auth<S>(
        &mut self,
        stream: &mut S,
        password: &str,
    ) -> Result<VncServerInit>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let sec = negotiate_rfb_3_8(stream, &self.config.preferred_security).await?;
        if sec != VncSecurityType::VncAuth {
            return Err(CoreError::Protocol(format!(
                "server selected {sec:?} security instead of VncAuth"
            )));
        }
        vnc_auth_exchange(stream, password).await?;
        read_security_result(stream).await?;
        let init = exchange_init(stream, self.config.shared_session).await?;
        self.apply_server_init(stream, init).await
    }

    /// 在已有异步流上完成 VeNCrypt 握手、TLS（如适用）、子类型认证与初始化。
    pub async fn handshake_vencrypt<S>(
        &mut self,
        mut stream: S,
        credentials: &VncCredentials,
        tls: &VncTlsConfig,
    ) -> Result<VncTransport<S>>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let security = negotiate_rfb_3_8(&mut stream, &self.config.preferred_security).await?;
        if security != VncSecurityType::VeNCrypt {
            return Err(CoreError::Protocol(format!(
                "server selected {security:?} security instead of VeNCrypt"
            )));
        }
        let subtype =
            negotiate_vencrypt(&mut stream, &self.config.preferred_vencrypt_subtypes).await?;
        let mut transport = match subtype {
            VncVeNCryptSubtype::Plain => VncTransport::Plain(stream),
            VncVeNCryptSubtype::TlsNone
            | VncVeNCryptSubtype::TlsVnc
            | VncVeNCryptSubtype::TlsPlain => {
                return Err(CoreError::Unimplemented(
                    "anonymous TLS VeNCrypt subtypes are not supported; use X.509 subtypes"
                        .to_owned(),
                ));
            }
            VncVeNCryptSubtype::X509None
            | VncVeNCryptSubtype::X509Vnc
            | VncVeNCryptSubtype::X509Plain => {
                let tls_stream = upgrade_vencrypt_tls(stream, &self.config.host, tls).await?;
                VncTransport::Tls(Box::new(tls_stream))
            }
        };
        authenticate_vencrypt(&mut transport, subtype, credentials).await?;
        let init = exchange_init(&mut transport, self.config.shared_session).await?;
        self.apply_server_init(&mut transport, init).await?;
        Ok(transport)
    }

    /// 在已有异步流上完成 RSA-AES（RA2/RA2ne/RA2_256/RA2ne_256）握手、认证与初始化。
    ///
    /// `verify_host_key` 在读取服务端 RSA 公钥后、发送客户端密钥前调用，供调用方
    /// 实现 TOFU/指纹固定；校验失败应返回错误中止握手。
    pub async fn handshake_rsa_aes<S, F>(
        &mut self,
        mut stream: S,
        credentials: &VncCredentials,
        verify_host_key: F,
    ) -> Result<VncRsaAesTransport<S>>
    where
        S: AsyncRead + AsyncWrite + Unpin,
        F: FnOnce(&RsaAesServerKey) -> Result<()>,
    {
        let security = negotiate_rfb_3_8(&mut stream, &self.config.preferred_security).await?;
        let Some(params) = RsaAesParams::for_security_type(security) else {
            return Err(CoreError::Protocol(format!(
                "server selected {security:?} security instead of RSA-AES"
            )));
        };
        let mut transport =
            rsa_aes::authenticate_rsa_aes(stream, params, Some(credentials), verify_host_key)
                .await?;
        read_security_result(&mut transport).await?;
        let init = exchange_init(&mut transport, self.config.shared_session).await?;
        self.apply_server_init(&mut transport, init).await?;
        Ok(transport)
    }

    /// 读取并处理下一批服务端消息：更新帧缓冲并维护 Tight/ZRLE 持久化 zlib 流。
    ///
    /// 服务端正常关闭连接时返回 `Ok(None)`；未知消息类型或截断的报文返回错误。
    pub async fn read_server_message<S>(&mut self, stream: &mut S) -> Result<Option<VncEvent>>
    where
        S: AsyncRead + Unpin,
    {
        loop {
            let mut msg_type = [0u8; 1];
            if stream.read(&mut msg_type).await? == 0 {
                return Ok(None);
            }
            match msg_type[0] {
                MSG_FRAMEBUFFER_UPDATE => {
                    let fb = self.framebuffer.as_mut().ok_or_else(|| {
                        CoreError::Protocol("VNC session handshake is not complete".into())
                    })?;
                    let decoder = self.decoder.as_mut().ok_or_else(|| {
                        CoreError::Protocol("VNC session handshake is not complete".into())
                    })?;
                    let count = read_framebuffer_update_rect_count(stream).await? as usize;
                    let mut rectangles = Vec::with_capacity(count);
                    for _ in 0..count {
                        rectangles
                            .push(apply_next_rectangle_with_state(stream, fb, decoder).await?);
                    }
                    return Ok(Some(VncEvent::FramebufferUpdated { rectangles }));
                }
                MSG_SET_COLOUR_MAP_ENTRIES => {
                    read_set_colour_map_entries(stream).await?;
                }
                MSG_BELL => return Ok(Some(VncEvent::Bell)),
                MSG_SERVER_CUT_TEXT => {
                    let text = read_server_cut_text(stream).await?;
                    return Ok(Some(VncEvent::ClipboardText(text)));
                }
                other => {
                    return Err(CoreError::Protocol(format!(
                        "unknown VNC server message type: {other}"
                    )));
                }
            }
        }
    }

    /// 在已完成握手与 `ServerInit` 的流上运行 RFB 3.8 解码器消息循环，直到服务端关闭。
    ///
    /// 每完成一次 `FramebufferUpdate` 就发送下一条增量更新请求；若更新包含
    /// `DesktopSize` 则改为非增量请求新尺寸。`on_event` 可在每次事件时读取帧缓冲。
    pub async fn connect<S, F>(&mut self, stream: &mut S, mut on_event: F) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
        F: FnMut(VncEvent, &Framebuffer) -> Result<()>,
    {
        if self.server_init.is_none() || self.framebuffer.is_none() || self.decoder.is_none() {
            return Err(CoreError::Protocol(
                "VNC session handshake is not complete".into(),
            ));
        }
        loop {
            let Some(event) = self.read_server_message(stream).await? else {
                return Ok(());
            };
            let resized = event.contains_desktop_size();
            if event.is_framebuffer_update() {
                let fb = self
                    .framebuffer
                    .as_ref()
                    .ok_or_else(|| CoreError::Protocol("VNC framebuffer unavailable".into()))?;
                let req =
                    encode_framebuffer_update_request(!resized, 0, 0, fb.width(), fb.height());
                stream.write_all(&req).await?;
                stream.flush().await?;
            }
            let fb = self
                .framebuffer
                .as_ref()
                .ok_or_else(|| CoreError::Protocol("VNC framebuffer unavailable".into()))?;
            on_event(event, fb)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    #[test]
    fn prefers_vencrypt_over_legacy_vnc_auth() {
        let cfg = VncConfig::lan_default("ubuntu.local");
        let chosen = select_vnc_security(&[2, 19, 1], &cfg.preferred_security).unwrap();
        assert_eq!(chosen, VncSecurityType::VeNCrypt);
        assert!(select_vnc_security(&[99], &cfg.preferred_security).is_err());
    }

    #[test]
    fn pixel_format_and_client_messages_encode_correctly() {
        let pf = PixelFormat::rgba32_le();
        let pf_bytes = pf.to_bytes();
        assert_eq!(PixelFormat::from_bytes(&pf_bytes), pf);

        let enc = encode_set_encodings(&[VncEncoding::Tight, VncEncoding::Zrle]);
        assert_eq!(enc[0], MSG_SET_ENCODINGS);
        assert_eq!(u16::from_be_bytes([enc[2], enc[3]]), 2);
        assert_eq!(i32::from_be_bytes([enc[4], enc[5], enc[6], enc[7]]), 7);

        let jpeg_q = encode_set_encodings(&[VncEncoding::JpegQualityHigh]);
        assert_eq!(
            i32::from_be_bytes([jpeg_q[4], jpeg_q[5], jpeg_q[6], jpeg_q[7]]),
            -23
        );
        assert!(VncConfig::lan_default("vnc.local")
            .preferred_encodings
            .contains(&VncEncoding::JpegQualityHigh));

        let key = encode_key_event(0x0041, true);
        assert_eq!(key[0], MSG_KEY_EVENT);
        assert_eq!(key[1], 1);
        assert_eq!(u32::from_be_bytes([key[4], key[5], key[6], key[7]]), 0x41);

        let ptr = encode_pointer_event(1, 320, 240);
        assert_eq!(ptr[0], MSG_POINTER_EVENT);
        assert_eq!(u16::from_be_bytes([ptr[2], ptr[3]]), 320);

        let cut = encode_client_cut_text("hello");
        assert_eq!(cut[0], MSG_CLIENT_CUT_TEXT);
        assert_eq!(u32::from_be_bytes([cut[4], cut[5], cut[6], cut[7]]), 5);
        assert_eq!(&cut[8..], b"hello");
    }

    #[test]
    fn rfb_3_8_handshake_and_framebuffer_header_over_duplex() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            let cfg = VncConfig::lan_default("wayvnc.local");

            let srv = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut cver = [0u8; 12];
                server.read_exact(&mut cver).await.unwrap();
                assert_eq!(&cver, RFB_VERSION_3_8);

                // 提供 None 安全类型以验证完整无认证初始化流程
                server
                    .write_all(&[1, VncSecurityType::None as u8])
                    .await
                    .unwrap();
                assert_eq!(server.read_u8().await.unwrap(), VncSecurityType::None as u8);
                server.write_u32(0).await.unwrap(); // SecurityResult OK

                assert_eq!(server.read_u8().await.unwrap(), 1); // shared=true
                server.write_u16(1920).await.unwrap();
                server.write_u16(1080).await.unwrap();
                server
                    .write_all(&PixelFormat::rgba32_le().to_bytes())
                    .await
                    .unwrap();
                let name = b"Ubuntu Desktop";
                server.write_u32(name.len() as u32).await.unwrap();
                server.write_all(name).await.unwrap();

                // 读取客户端下发的 SetPixelFormat + SetEncodings + FramebufferUpdateRequest
                let mut pf_msg = [0u8; 20];
                server.read_exact(&mut pf_msg).await.unwrap();
                assert_eq!(pf_msg[0], MSG_SET_PIXEL_FORMAT);

                let mut enc_hdr = [0u8; 4];
                server.read_exact(&mut enc_hdr).await.unwrap();
                assert_eq!(enc_hdr[0], MSG_SET_ENCODINGS);
                let enc_count = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
                let mut enc_body = vec![0u8; enc_count * 4];
                server.read_exact(&mut enc_body).await.unwrap();

                let mut req_msg = [0u8; 10];
                server.read_exact(&mut req_msg).await.unwrap();
                assert_eq!(req_msg[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);

                // 回发一条 FramebufferUpdate 头 + 1 个矩形头
                server
                    .write_all(&[MSG_FRAMEBUFFER_UPDATE, 0])
                    .await
                    .unwrap();
                server.write_u16(1).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(64).await.unwrap();
                server.write_u16(64).await.unwrap();
                server.write_i32(VncEncoding::Raw as i32).await.unwrap();
            });

            let mut session = VncSession::new(cfg);
            let init = session.handshake_none(&mut client).await.unwrap();
            assert_eq!(init.width, 1920);
            assert_eq!(init.height, 1080);
            assert_eq!(init.name, "Ubuntu Desktop");
            assert_eq!(session.server_init(), Some(&init));

            assert_eq!(client.read_u8().await.unwrap(), MSG_FRAMEBUFFER_UPDATE);
            let count = read_framebuffer_update_rect_count(&mut client)
                .await
                .unwrap();
            assert_eq!(count, 1);
            let rect = read_rectangle_header(&mut client).await.unwrap();
            assert_eq!(rect.width, 64);
            assert_eq!(rect.encoding, VncEncoding::Raw as i32);

            srv.await.unwrap();
        });
    }

    #[test]
    fn server_cut_text_and_apply_next_rectangle_over_duplex() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            let srv = tokio::spawn(async move {
                // ServerCutText: pad(3) + len + body
                server.write_all(&[0, 0, 0]).await.unwrap();
                let msg = b"clip-ok";
                server.write_u32(msg.len() as u32).await.unwrap();
                server.write_all(msg).await.unwrap();

                // Raw 1x1 red pixel at (0,0)
                server.write_u16(0).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_i32(VncEncoding::Raw as i32).await.unwrap();
                server.write_all(&[255, 0, 0, 255]).await.unwrap();

                // DesktopSize resize to 4x4
                server.write_u16(0).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(4).await.unwrap();
                server.write_u16(4).await.unwrap();
                server
                    .write_i32(VncEncoding::DesktopSize as i32)
                    .await
                    .unwrap();
            });

            let text = read_server_cut_text(&mut client).await.unwrap();
            assert_eq!(text, "clip-ok");

            let mut fb = Framebuffer::new(2, 2);
            apply_next_rectangle(&mut client, &mut fb).await.unwrap();
            assert_eq!(fb.pixel_at(0, 0), Some([255, 0, 0, 255]));

            apply_next_rectangle(&mut client, &mut fb).await.unwrap();
            assert_eq!((fb.width(), fb.height()), (4, 4));
            srv.await.unwrap();
        });
    }

    #[test]
    fn apply_next_rectangle_handles_tight_fill_over_duplex() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(256);
            let srv = tokio::spawn(async move {
                server.write_u16(1).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x80).await.unwrap(); // Tight Fill
                server.write_all(&[12, 34, 56]).await.unwrap();
            });

            let mut fb = Framebuffer::new(4, 4);
            apply_next_rectangle(&mut client, &mut fb).await.unwrap();
            assert_eq!(fb.pixel_at(1, 1), Some([12, 34, 56, 255]));
            assert_eq!(fb.pixel_at(2, 2), Some([12, 34, 56, 255]));
            assert_eq!(fb.pixel_at(0, 0), Some([0, 0, 0, 0]));
            srv.await.unwrap();
        });
    }

    #[test]
    fn apply_next_rectangle_handles_tight_basic_over_duplex() {
        use flate2::{Compress, Compression, FlushCompress, Status};

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            let srv = tokio::spawn(async move {
                // 1) 小矩形（2x1 RGB = 6 字节 < 12）：直接明文无压缩，control = 0x00 (Basic, stream 0)
                server.write_u16(0).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x00).await.unwrap();
                server.write_all(&[200, 10, 20, 30, 40, 250]).await.unwrap();

                // 2) 大矩形（4x2 RGB = 24 字节 >= 12）：zlib 压缩，复用 stream 0
                let raw: Vec<u8> = [11u8, 22, 33].repeat(8);
                let mut comp = Compress::new(Compression::default(), true);
                let mut zbuf = vec![0u8; 128];
                let status = comp.compress(&raw, &mut zbuf, FlushCompress::Sync).unwrap();
                assert_eq!(status, Status::Ok);
                zbuf.truncate(comp.total_out() as usize);
                let len_bytes = tight::encode_compact_length(zbuf.len()).unwrap();

                server.write_u16(0).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_u16(4).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x00).await.unwrap(); // stream 0, no explicit filter
                server.write_all(&len_bytes).await.unwrap();
                server.write_all(&zbuf).await.unwrap();

                // 3) 显式 2 色调色板（2x1 -> 1 字节 < 12），control = 0x41 (普通明文 + reset stream 0 + explicit_filter)
                server.write_u16(2).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x41).await.unwrap();
                server.write_u8(1).await.unwrap(); // Palette filter
                server.write_u8(1).await.unwrap(); // num_colors - 1 => 2 colors
                server.write_all(&[0, 0, 0, 255, 255, 0]).await.unwrap();
                server.write_u8(0b0100_0000).await.unwrap(); // col0=black, col1=yellow

                // 4) 大矩形（4x1 RGB = 12 字节）：stream 0 已在第 3 步被明文路径重置，
                //    此处用全新压缩器且 control = 0x00（无 reset 位），验证 reset_mask 生效
                let raw4: Vec<u8> = [7u8, 8, 9].repeat(4);
                let mut comp4 = Compress::new(Compression::default(), true);
                let mut zbuf4 = vec![0u8; 128];
                let status4 = comp4
                    .compress(&raw4, &mut zbuf4, FlushCompress::Sync)
                    .unwrap();
                assert_eq!(status4, Status::Ok);
                zbuf4.truncate(comp4.total_out() as usize);
                let len_bytes4 = tight::encode_compact_length(zbuf4.len()).unwrap();

                server.write_u16(0).await.unwrap();
                server.write_u16(3).await.unwrap();
                server.write_u16(4).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x00).await.unwrap();
                server.write_all(&len_bytes4).await.unwrap();
                server.write_all(&zbuf4).await.unwrap();
            });

            let mut fb = Framebuffer::new(4, 4);
            let mut tight_state = TightDecoderState::new();

            apply_next_rectangle_with_tight(&mut client, &mut fb, &mut tight_state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(0, 0), Some([200, 10, 20, 255]));
            assert_eq!(fb.pixel_at(1, 0), Some([30, 40, 250, 255]));

            apply_next_rectangle_with_tight(&mut client, &mut fb, &mut tight_state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(0, 1), Some([11, 22, 33, 255]));
            assert_eq!(fb.pixel_at(3, 2), Some([11, 22, 33, 255]));

            apply_next_rectangle_with_tight(&mut client, &mut fb, &mut tight_state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(2, 0), Some([0, 0, 0, 255]));
            assert_eq!(fb.pixel_at(3, 0), Some([255, 255, 0, 255]));

            apply_next_rectangle_with_tight(&mut client, &mut fb, &mut tight_state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(0, 3), Some([7, 8, 9, 255]));
            assert_eq!(fb.pixel_at(3, 3), Some([7, 8, 9, 255]));

            srv.await.unwrap();
        });
    }

    #[test]
    fn apply_next_rectangle_handles_tight_non_compact_pixel_format() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            let srv = tokio::spawn(async move {
                // 1) Fill：RGB565 LE 2 字节 TPIXEL 0xF800（红）
                server.write_u16(0).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x80).await.unwrap();
                server.write_all(&[0x00, 0xF8]).await.unwrap();

                // 2) Copy 3x1（6 字节 < 12，明文）：绿 0x07E0、蓝 0x001F、红 0xF800
                server.write_u16(0).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_u16(3).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x00).await.unwrap();
                server
                    .write_all(&[0xE0, 0x07, 0x1F, 0x00, 0x00, 0xF8])
                    .await
                    .unwrap();

                // 3) 2 色调色板（1 字节索引 < 12，明文）：白 0xFFFF / 黑 0x0000
                server.write_u16(0).await.unwrap();
                server.write_u16(3).await.unwrap();
                server.write_u16(4).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x40).await.unwrap(); // Basic, explicit filter, stream 0
                server.write_u8(1).await.unwrap(); // Palette filter
                server.write_u8(1).await.unwrap(); // num_colors - 1 => 2 colors
                server.write_all(&[0xFF, 0xFF, 0x00, 0x00]).await.unwrap();
                server.write_u8(0b0110_0000).await.unwrap();
            });

            let rgb565_le = PixelFormat {
                bits_per_pixel: 16,
                depth: 16,
                big_endian: false,
                true_color: true,
                red_max: 31,
                green_max: 63,
                blue_max: 31,
                red_shift: 11,
                green_shift: 5,
                blue_shift: 0,
            };
            let mut fb = Framebuffer::new(4, 4);
            let mut state = VncDecoderState::new(rgb565_le).unwrap();

            apply_next_rectangle_with_state(&mut client, &mut fb, &mut state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(1, 1), Some([255, 0, 0, 255]));

            apply_next_rectangle_with_state(&mut client, &mut fb, &mut state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(0, 2), Some([0, 255, 0, 255]));
            assert_eq!(fb.pixel_at(1, 2), Some([0, 0, 255, 255]));
            assert_eq!(fb.pixel_at(2, 2), Some([255, 0, 0, 255]));

            apply_next_rectangle_with_state(&mut client, &mut fb, &mut state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(0, 3), Some([255, 255, 255, 255]));
            assert_eq!(fb.pixel_at(1, 3), Some([0, 0, 0, 255]));
            assert_eq!(fb.pixel_at(2, 3), Some([0, 0, 0, 255]));
            assert_eq!(fb.pixel_at(3, 3), Some([255, 255, 255, 255]));

            srv.await.unwrap();
        });
    }

    #[test]
    fn apply_next_rectangle_handles_tight_jpeg_over_duplex() {
        use flate2::{Compress, Compression, FlushCompress, Status};

        const JPEG_SOLID: &[u8] = include_bytes!("../tests/fixtures/tight_jpeg_solid.jpg");

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(4096);
            let srv = tokio::spawn(async move {
                // 1) 16x16 Tight JPEG，control = 0x91（JPEG + 重置 zlib 流 0）
                let len_bytes = tight::encode_compact_length(JPEG_SOLID.len()).unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(16).await.unwrap();
                server.write_u16(16).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x91).await.unwrap();
                server.write_all(&len_bytes).await.unwrap();
                server.write_all(JPEG_SOLID).await.unwrap();

                // 2) 紧随其后的 Basic 压缩矩形（4x1 紧凑 RGB = 12 字节 >= 12）
                //    使用全新压缩器且 control = 0x00，验证 JPEG 控制字节的 reset_mask 已生效
                let raw: Vec<u8> = [7u8, 8, 9].repeat(4);
                let mut comp = Compress::new(Compression::default(), true);
                let mut zbuf = vec![0u8; 128];
                let status = comp.compress(&raw, &mut zbuf, FlushCompress::Sync).unwrap();
                assert_eq!(status, Status::Ok);
                zbuf.truncate(comp.total_out() as usize);
                let len2 = tight::encode_compact_length(zbuf.len()).unwrap();

                server.write_u16(0).await.unwrap();
                server.write_u16(17).await.unwrap();
                server.write_u16(4).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_i32(VncEncoding::Tight as i32).await.unwrap();
                server.write_u8(0x00).await.unwrap();
                server.write_all(&len2).await.unwrap();
                server.write_all(&zbuf).await.unwrap();
            });

            let mut fb = Framebuffer::new(16, 18);
            let mut state = VncDecoderState::default();

            apply_next_rectangle_with_state(&mut client, &mut fb, &mut state)
                .await
                .unwrap();
            let px = fb.pixel_at(8, 8).unwrap();
            assert_eq!(px[3], 255);
            for (actual, expected) in px[..3].iter().zip([200u8, 50, 100]) {
                assert!((*actual as i32 - expected as i32).abs() <= 12);
            }

            apply_next_rectangle_with_state(&mut client, &mut fb, &mut state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(0, 17), Some([7, 8, 9, 255]));
            assert_eq!(fb.pixel_at(3, 17), Some([7, 8, 9, 255]));

            srv.await.unwrap();
        });
    }

    #[test]
    fn apply_next_rectangle_handles_zrle_over_duplex() {
        use flate2::{Compress, Compression, FlushCompress, Status};

        fn compress_sync(comp: &mut Compress, data: &[u8]) -> Vec<u8> {
            let mut out = vec![0u8; data.len() + 64];
            let before_in = comp.total_in();
            let before_out = comp.total_out();
            let mut in_off = 0usize;
            let mut out_off = 0usize;
            loop {
                let status = comp
                    .compress(&data[in_off..], &mut out[out_off..], FlushCompress::Sync)
                    .unwrap();
                in_off = (comp.total_in() - before_in) as usize;
                out_off = (comp.total_out() - before_out) as usize;
                if in_off == data.len() && matches!(status, Status::Ok | Status::StreamEnd) {
                    break;
                }
                if out_off == out.len() {
                    out.resize(out.len() * 2, 0);
                }
            }
            out.truncate(out_off);
            out
        }

        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(4096);
            let srv = tokio::spawn(async move {
                // 服务端只维护一条持久 zlib 流，矩形间仅 Z_SYNC_FLUSH
                let mut comp = Compress::new(Compression::default(), true);

                // 矩形 1：(0,0) 2x2 纯色，rgba32_le 下 CPIXEL 字节序为 [B,G,R]
                let mut tiles1 = vec![1u8];
                tiles1.extend_from_slice(&[30, 20, 10]);
                let z1 = compress_sync(&mut comp, &tiles1);

                // 矩形 2：(2,1) 2x1 Raw：红 [255,0,0] => [0,0,255]，蓝 [0,0,255] => [255,0,0]
                let mut tiles2 = vec![0u8];
                tiles2.extend_from_slice(&[0, 0, 255]);
                tiles2.extend_from_slice(&[255, 0, 0]);
                let z2 = compress_sync(&mut comp, &tiles2);

                server.write_u16(0).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_i32(VncEncoding::Zrle as i32).await.unwrap();
                server.write_u32(z1.len() as u32).await.unwrap();
                server.write_all(&z1).await.unwrap();

                server.write_u16(2).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_u16(2).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_i32(VncEncoding::Zrle as i32).await.unwrap();
                server.write_u32(z2.len() as u32).await.unwrap();
                server.write_all(&z2).await.unwrap();
            });

            let mut fb = Framebuffer::new(4, 2);
            let mut state = VncDecoderState::new(PixelFormat::rgba32_le()).unwrap();

            apply_next_rectangle_with_state(&mut client, &mut fb, &mut state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(0, 0), Some([10, 20, 30, 255]));
            assert_eq!(fb.pixel_at(1, 1), Some([10, 20, 30, 255]));

            apply_next_rectangle_with_state(&mut client, &mut fb, &mut state)
                .await
                .unwrap();
            assert_eq!(fb.pixel_at(2, 1), Some([255, 0, 0, 255]));
            assert_eq!(fb.pixel_at(3, 1), Some([0, 0, 255, 255]));

            srv.await.unwrap();
        });
    }

    fn vnc_auth_config(host: &str) -> VncConfig {
        let mut cfg = VncConfig::lan_default(host);
        cfg.preferred_security = vec![VncSecurityType::VncAuth];
        cfg
    }

    #[test]
    fn vnc_auth_handshake_over_duplex() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            let cfg = vnc_auth_config("vnc-auth.local");
            let challenge: [u8; 16] = std::array::from_fn(|i| i as u8);
            let expected = vnc_auth_response("pass12", &challenge).unwrap();

            let srv = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut cver = [0u8; 12];
                server.read_exact(&mut cver).await.unwrap();
                assert_eq!(&cver, RFB_VERSION_3_8);

                server
                    .write_all(&[1, VncSecurityType::VncAuth as u8])
                    .await
                    .unwrap();
                assert_eq!(
                    server.read_u8().await.unwrap(),
                    VncSecurityType::VncAuth as u8
                );
                server.write_all(&challenge).await.unwrap();
                let mut resp = [0u8; 16];
                server.read_exact(&mut resp).await.unwrap();
                assert_eq!(resp, expected);
                server.write_u32(0).await.unwrap();

                assert_eq!(server.read_u8().await.unwrap(), 1); // shared=true
                server.write_u16(1280).await.unwrap();
                server.write_u16(720).await.unwrap();
                server
                    .write_all(&PixelFormat::rgba32_le().to_bytes())
                    .await
                    .unwrap();
                let name = b"TigerVNC";
                server.write_u32(name.len() as u32).await.unwrap();
                server.write_all(name).await.unwrap();

                let mut pf_msg = [0u8; 20];
                server.read_exact(&mut pf_msg).await.unwrap();
                assert_eq!(pf_msg[0], MSG_SET_PIXEL_FORMAT);
                let mut enc_hdr = [0u8; 4];
                server.read_exact(&mut enc_hdr).await.unwrap();
                assert_eq!(enc_hdr[0], MSG_SET_ENCODINGS);
                let enc_count = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
                let mut enc_body = vec![0u8; enc_count * 4];
                server.read_exact(&mut enc_body).await.unwrap();
                let mut req_msg = [0u8; 10];
                server.read_exact(&mut req_msg).await.unwrap();
                assert_eq!(req_msg[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
            });

            let mut session = VncSession::new(cfg);
            let init = session
                .handshake_vnc_auth(&mut client, "pass12")
                .await
                .unwrap();
            assert_eq!(init.width, 1280);
            assert_eq!(init.height, 720);
            assert_eq!(init.name, "TigerVNC");
            assert_eq!(session.server_init(), Some(&init));
            srv.await.unwrap();
        });
    }

    #[test]
    fn vnc_auth_handshake_reports_security_failure() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            let cfg = vnc_auth_config("vnc-auth-fail.local");

            let srv = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut cver = [0u8; 12];
                server.read_exact(&mut cver).await.unwrap();
                server
                    .write_all(&[1, VncSecurityType::VncAuth as u8])
                    .await
                    .unwrap();
                assert_eq!(
                    server.read_u8().await.unwrap(),
                    VncSecurityType::VncAuth as u8
                );
                server.write_all(&[0u8; 16]).await.unwrap();
                let mut resp = [0u8; 16];
                server.read_exact(&mut resp).await.unwrap();
                server.write_u32(1).await.unwrap();
                let reason = b"Authentication failed";
                server.write_u32(reason.len() as u32).await.unwrap();
                server.write_all(reason).await.unwrap();
            });

            let mut session = VncSession::new(cfg);
            let err = session
                .handshake_vnc_auth(&mut client, "wrong-pass")
                .await
                .unwrap_err();
            assert!(
                matches!(&err, CoreError::Protocol(msg) if msg.contains("Authentication failed")),
                "unexpected error: {err:?}"
            );
            assert!(session.server_init().is_none());
            srv.await.unwrap();
        });
    }

    #[test]
    fn vnc_auth_handshake_rejects_other_selected_security() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(1024);
            let cfg = VncConfig::lan_default("vnc-sec.local");

            let srv = tokio::spawn(async move {
                server.write_all(RFB_VERSION_3_8).await.unwrap();
                let mut cver = [0u8; 12];
                server.read_exact(&mut cver).await.unwrap();
                server
                    .write_all(&[
                        2,
                        VncSecurityType::VeNCrypt as u8,
                        VncSecurityType::VncAuth as u8,
                    ])
                    .await
                    .unwrap();
                assert_eq!(
                    server.read_u8().await.unwrap(),
                    VncSecurityType::VeNCrypt as u8
                );
            });

            let mut session = VncSession::new(cfg);
            let err = session
                .handshake_vnc_auth(&mut client, "pass12")
                .await
                .unwrap_err();
            assert!(
                matches!(&err, CoreError::Protocol(msg) if msg.contains("instead of VncAuth")),
                "unexpected error: {err:?}"
            );
            assert!(session.server_init().is_none());
            srv.await.unwrap();
        });
    }

    async fn serve_none_handshake(server: &mut tokio::io::DuplexStream, width: u16, height: u16) {
        server.write_all(RFB_VERSION_3_8).await.unwrap();
        let mut cver = [0u8; 12];
        server.read_exact(&mut cver).await.unwrap();
        assert_eq!(&cver, RFB_VERSION_3_8);
        server
            .write_all(&[1, VncSecurityType::None as u8])
            .await
            .unwrap();
        assert_eq!(server.read_u8().await.unwrap(), VncSecurityType::None as u8);
        server.write_u32(0).await.unwrap();
        assert_eq!(server.read_u8().await.unwrap(), 1);
        server.write_u16(width).await.unwrap();
        server.write_u16(height).await.unwrap();
        server
            .write_all(&PixelFormat::rgba32_le().to_bytes())
            .await
            .unwrap();
        let name = b"Loop";
        server.write_u32(name.len() as u32).await.unwrap();
        server.write_all(name).await.unwrap();
    }

    async fn read_client_init_and_request(server: &mut tokio::io::DuplexStream) -> [u8; 10] {
        let mut pf_msg = [0u8; 20];
        server.read_exact(&mut pf_msg).await.unwrap();
        assert_eq!(pf_msg[0], MSG_SET_PIXEL_FORMAT);
        let mut enc_hdr = [0u8; 4];
        server.read_exact(&mut enc_hdr).await.unwrap();
        assert_eq!(enc_hdr[0], MSG_SET_ENCODINGS);
        let enc_count = u16::from_be_bytes([enc_hdr[2], enc_hdr[3]]) as usize;
        let mut enc_body = vec![0u8; enc_count * 4];
        server.read_exact(&mut enc_body).await.unwrap();
        let mut req = [0u8; 10];
        server.read_exact(&mut req).await.unwrap();
        assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
        req
    }

    async fn send_tight_fill(
        server: &mut tokio::io::DuplexStream,
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        rgb: [u8; 3],
    ) {
        server
            .write_all(&[MSG_FRAMEBUFFER_UPDATE, 0])
            .await
            .unwrap();
        server.write_u16(1).await.unwrap();
        server.write_u16(x).await.unwrap();
        server.write_u16(y).await.unwrap();
        server.write_u16(width).await.unwrap();
        server.write_u16(height).await.unwrap();
        server.write_i32(VncEncoding::Tight as i32).await.unwrap();
        server.write_u8(0x80).await.unwrap();
        server.write_all(&rgb).await.unwrap();
    }

    #[test]
    fn vnc_decoder_loop_handles_updates_clipboard_bell_colourmap_and_resize() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, mut server) = duplex(8192);
            let srv = tokio::spawn(async move {
                serve_none_handshake(&mut server, 640, 480).await;
                let req = read_client_init_and_request(&mut server).await;
                assert_eq!(req[1], 0);
                assert_eq!(u16::from_be_bytes([req[6], req[7]]), 640);
                assert_eq!(u16::from_be_bytes([req[8], req[9]]), 480);

                server.write_u8(MSG_BELL).await.unwrap();
                server.write_u8(MSG_SERVER_CUT_TEXT).await.unwrap();
                server.write_all(&[0, 0, 0]).await.unwrap();
                let clip = b"clip-loop";
                server.write_u32(clip.len() as u32).await.unwrap();
                server.write_all(clip).await.unwrap();

                server.write_u8(MSG_SET_COLOUR_MAP_ENTRIES).await.unwrap();
                server.write_u8(0).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(1).await.unwrap();
                server.write_all(&[0, 255, 0, 0, 0, 0]).await.unwrap();

                send_tight_fill(&mut server, 10, 20, 2, 2, [255, 0, 0]).await;
                let mut req = [0u8; 10];
                server.read_exact(&mut req).await.unwrap();
                assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
                assert_eq!(req[1], 1);
                assert_eq!(u16::from_be_bytes([req[6], req[7]]), 640);
                assert_eq!(u16::from_be_bytes([req[8], req[9]]), 480);

                server
                    .write_all(&[MSG_FRAMEBUFFER_UPDATE, 0])
                    .await
                    .unwrap();
                server.write_u16(1).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(0).await.unwrap();
                server.write_u16(800).await.unwrap();
                server.write_u16(600).await.unwrap();
                server
                    .write_i32(VncEncoding::DesktopSize as i32)
                    .await
                    .unwrap();
                server.read_exact(&mut req).await.unwrap();
                assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
                assert_eq!(req[1], 0);
                assert_eq!(u16::from_be_bytes([req[6], req[7]]), 800);
                assert_eq!(u16::from_be_bytes([req[8], req[9]]), 600);

                send_tight_fill(&mut server, 0, 0, 2, 2, [0, 255, 0]).await;
                server.read_exact(&mut req).await.unwrap();
                assert_eq!(req[0], MSG_FRAMEBUFFER_UPDATE_REQUEST);
                assert_eq!(req[1], 1);
                assert_eq!(u16::from_be_bytes([req[6], req[7]]), 800);
                assert_eq!(u16::from_be_bytes([req[8], req[9]]), 600);
            });

            let mut session = VncSession::new(VncConfig::lan_default("vnc-loop.local"));
            session.handshake_none(&mut client).await.unwrap();
            assert_eq!(session.framebuffer().unwrap().width(), 640);
            let mut events = Vec::new();
            let mut pixel_checks = Vec::new();
            session
                .connect(&mut client, |event, fb| {
                    if matches!(&event, VncEvent::FramebufferUpdated { .. }) {
                        pixel_checks.push((
                            fb.width(),
                            fb.height(),
                            fb.pixel_at(10, 20),
                            fb.pixel_at(0, 0),
                        ));
                    }
                    events.push(event);
                    Ok(())
                })
                .await
                .unwrap();

            assert_eq!(
                events,
                vec![
                    VncEvent::Bell,
                    VncEvent::ClipboardText("clip-loop".into()),
                    VncEvent::FramebufferUpdated {
                        rectangles: vec![RectangleHeader {
                            x: 10,
                            y: 20,
                            width: 2,
                            height: 2,
                            encoding: VncEncoding::Tight as i32,
                        }]
                    },
                    VncEvent::FramebufferUpdated {
                        rectangles: vec![RectangleHeader {
                            x: 0,
                            y: 0,
                            width: 800,
                            height: 600,
                            encoding: VncEncoding::DesktopSize as i32,
                        }]
                    },
                    VncEvent::FramebufferUpdated {
                        rectangles: vec![RectangleHeader {
                            x: 0,
                            y: 0,
                            width: 2,
                            height: 2,
                            encoding: VncEncoding::Tight as i32,
                        }]
                    },
                ]
            );
            assert_eq!(
                pixel_checks,
                vec![
                    (640, 480, Some([255, 0, 0, 255]), Some([0, 0, 0, 0])),
                    (800, 600, Some([0, 0, 0, 0]), Some([0, 0, 0, 0])),
                    (800, 600, Some([0, 0, 0, 0]), Some([0, 255, 0, 255])),
                ]
            );
            let fb = session.framebuffer().unwrap();
            assert_eq!((fb.width(), fb.height()), (800, 600));
            assert_eq!(fb.pixel_at(0, 0), Some([0, 255, 0, 255]));
            srv.await.unwrap();
        });
    }

    #[test]
    fn vnc_decoder_loop_reports_incomplete_handshake_and_unknown_messages() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (mut client, _server) = duplex(64);
            let mut session = VncSession::new(VncConfig::lan_default("vnc-bad.local"));
            let err = session
                .connect(&mut client, |_, _| Ok(()))
                .await
                .unwrap_err();
            assert!(
                matches!(&err, CoreError::Protocol(msg) if msg.contains("handshake is not complete")),
                "unexpected error: {err:?}"
            );

            let (mut client, mut server) = duplex(1024);
            let srv = tokio::spawn(async move {
                serve_none_handshake(&mut server, 64, 64).await;
                let _ = read_client_init_and_request(&mut server).await;
                server.write_u8(0x7f).await.unwrap();
                server.flush().await.unwrap();
            });
            let mut session = VncSession::new(VncConfig::lan_default("vnc-bad.local"));
            session.handshake_none(&mut client).await.unwrap();
            let err = session
                .connect(&mut client, |_, _| Ok(()))
                .await
                .unwrap_err();
            assert!(
                matches!(&err, CoreError::Protocol(msg) if msg.contains("unknown VNC server message type: 127")),
                "unexpected error: {err:?}"
            );
            srv.await.unwrap();
        });
    }
}
