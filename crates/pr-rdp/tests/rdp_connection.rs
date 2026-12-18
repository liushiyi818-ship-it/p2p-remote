//! 进程内 ironrdp-server 回环集成测试：TLS 指纹固定、严格校验与 NLA/CredSSP 连接。

use std::net::SocketAddr;
use std::num::{NonZeroU16, NonZeroUsize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use ironrdp::cliprdr::backend::{ClipboardMessage, CliprdrBackend, CliprdrBackendFactory};
use ironrdp::cliprdr::pdu::{
    ClipboardFormat, ClipboardFormatId, ClipboardGeneralCapabilityFlags, FileContentsRequest,
    FileContentsResponse, FormatDataRequest, FormatDataResponse, LockDataId,
    OwnedFormatDataResponse,
};
use ironrdp::displaycontrol::pdu::DisplayControlMonitorLayout;
use ironrdp::dvc::encode_dvc_messages;
use ironrdp::pdu::geometry::ExclusiveRectangle;
use ironrdp::pdu::rdp::capability_sets::BitmapCodecs;
use ironrdp::rdpsnd::pdu::{AudioFormat, WaveFormat};
use ironrdp::rdpsnd::server::{NegotiatedFormat, RdpsndError, RdpsndServerHandler};
use ironrdp_egfx::decode::{DecodedFrame, DecoderResult, H264Decoder};
use ironrdp_egfx::pdu::{Avc420Region, CapabilitiesAdvertisePdu, CapabilitySet};
use ironrdp_egfx::server::{GraphicsPipelineHandler, GraphicsPipelineServer};
use ironrdp_server::{
    BitmapUpdate, CliprdrServerFactory, Credentials, CsReadyPdu, DesktopSize, DisplayContext,
    DisplayUpdate, EgfxServerMessage, GfxContext, GfxDvcBridge, GfxServerFactory, GfxServerHandle,
    KeyboardEvent, MouseButton as ServerMouseButton, MouseEvent, PenContactFlags, PenEventPdu,
    PixelFormat, RdpInputProtocolVersion, RdpServer, RdpServerDisplay, RdpServerDisplayUpdates,
    RdpServerHandle, RdpServerInputHandler, RdpeiHandler, RdpeiServer, RdpeiServerFactory,
    RdpsndServerMessage, RdpsndTransport, ServerEvent, ServerEventSender, ServerResult,
    SoundServerFactory, TlsIdentityCtx, TouchContactFlags, TouchEventPdu,
};
use ironrdp_svc::ChannelFlags;
use pr_core::{CoreError, InputEvent};
use pr_rdp::{
    RdpAudioFormat, RdpConfig, RdpConnectProgress, RdpContactPhase, RdpEndReason, RdpPenEvent,
    RdpRect, RdpSession, RdpSessionEvent, RdpTouchEvent,
};
use tokio::sync::mpsc;

const CERT_PEM: &str = "-----BEGIN CERTIFICATE-----
MIIDJzCCAg+gAwIBAgIUWyyvrjdh2/+4T7/oXBMIadO5984wDQYJKoZIhvcNAQEL
BQAwFDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTIxODA2NDkwNFoYDzIxMjYx
MTI0MDY0OTA0WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwggEiMA0GCSqGSIb3DQEB
AQUAA4IBDwAwggEKAoIBAQCPd+YaHnKE/bvlrMAOkM3z8VDb7+mY2O1nJhd9VlTr
bZQeuLErmzUZZ4BrMexp7DrAd17OFVELgjSM4I/C/+AbEiEKztcdJj9IlyqVYSqs
JC49pP4BJNeDgHrTyxRzfWDxXvGm1GdVSFdY5g0pUyE7w1Dd5kwqOGLT90JcqGL1
a3lJ8iHNgzDWb0v3w3kXgjvn+jXKhZtAeX/36CGhE9rOvEM8YAKA+I0BEUmAQiEO
JEEGKAfOixTl6Tm2SwNC1ntv7yizAxTEsBr8kwTxfDBNvNeKM2HuvlW5CuhRaAA0
bBks0mn5K0B8dqTM8Av0BndG6ZPUL6q9cNhanZS7VS0JAgMBAAGjbzBtMB0GA1Ud
DgQWBBSi4H36/03hOxBNeA+JYpQFagOg2jAfBgNVHSMEGDAWgBSi4H36/03hOxBN
eA+JYpQFagOg2jAPBgNVHRMBAf8EBTADAQH/MBoGA1UdEQQTMBGCCWxvY2FsaG9z
dIcEfwAAATANBgkqhkiG9w0BAQsFAAOCAQEATnjlt3sbseqOmUrpmEnDglw0tFMU
vlGkd/ksqHCzLKRqaqRQU2TJQeuXYsv7SEiuw/3oQQ/G5iDYcvSauSanBayDFGe5
bRxR+PsTtZWJxLpLgWdmo21F+65u1Xwqaszs08uA2MuOweq2KsLnL7M5iWUOExX0
9cvKd/D23kRP7ya3f1q65oVUwn25D1vflmPnVJNyy7/0RNk/H3NqL2FPkExMO0BG
75v25rXyqB0fvSZJaBCmFPBZuizrpT7smSdrnfsxjXDUQeaz585Vviq/bkEUQ7+U
Ap5lu/7Nr+R89mvC8spyijuu6/5xWwPs8lGHH4ATb5j8M4hF+bpIQA5Dsg==
-----END CERTIFICATE-----
";

const KEY_PEM: &str = "-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQCPd+YaHnKE/bvl
rMAOkM3z8VDb7+mY2O1nJhd9VlTrbZQeuLErmzUZZ4BrMexp7DrAd17OFVELgjSM
4I/C/+AbEiEKztcdJj9IlyqVYSqsJC49pP4BJNeDgHrTyxRzfWDxXvGm1GdVSFdY
5g0pUyE7w1Dd5kwqOGLT90JcqGL1a3lJ8iHNgzDWb0v3w3kXgjvn+jXKhZtAeX/3
6CGhE9rOvEM8YAKA+I0BEUmAQiEOJEEGKAfOixTl6Tm2SwNC1ntv7yizAxTEsBr8
kwTxfDBNvNeKM2HuvlW5CuhRaAA0bBks0mn5K0B8dqTM8Av0BndG6ZPUL6q9cNha
nZS7VS0JAgMBAAECggEACIINQMZGd1GOx4ePmi2HMSzB5VEccsaGiaPuJ64regy1
CH9ebl4Vb4y+Rl0fDocGUuyhUCpedIbDtAkLLX68HQ7dq8TpZ96hSR5B1br961h3
74rtz0aOi0tevVmhPFoWminNvd2BxUJ1f52g8S7vXRpvnMEwCh7u6XAT3OfVeoVO
4GG2SYvp6Bh7XCkNNhqe1tQ6lJJo9TXRmV5MonxtZaUUyF5nX2BUq6iylEZfWJay
CvsPjpf1Cs3h3swqpEm3PGFqWOkulVCKD3dTh7oEe63KPBBIqlzPIMgvGocpeObv
3dQhrfyUtxgV0CCrUqk6jjMj/mVFnRA6G+d5UvYW2wKBgQDBOQ8wPqn5YoItrUKH
p2dnuJeNv+lhIN3rVY/X68fXutRVhKsNlhQq6gEAj6Lmk7bi3LOfjT3cdykHHnZl
3L6aVRTE0kd7T9i8yjCKv3c0I+ltZQt6p6S43qJDzJWxM7gwm9xmx+YkP8IN+5PJ
z4Fa8VpYBuxbdG6nSrUBDn4JSwKBgQC+FJouG4gRrSQOV2MMCeuJ4143WkeM6bVp
8E68mRFlcsqwAGn7WrEAkligWZZk3hWWsuqjwfFj2ySrWiRJlV0bKX+9RgmWuRtB
FRSWYkPxJntBLyqwEeEp321cHWO/VpGr+3A7XvdF0mfsd2raA9AFvu/iN7CV+Tf+
y6E5xKhiewKBgQCYXkZ75O5kminNmzM7heclA4t/XDbNQP2+9lnYCzYsCEgop9W7
gP2mWaEwsBPlf9ZYT3HV/6soj07rLjpvWQN08GLQUoHL28suFMLypsl5dFg+y8+h
iVF79xQ+IrZoZkB5FG9ZHYl+TEjafeis29VFwc1cXRlFhSs9AMx7aNI6wQKBgDde
4wb5aCrWCAHRfP3dyepR/HkdaGhpEDq7EQSphkLKLLcWd8kLwzIKb5zOXBwoAZvz
pJxte7b9+HGeAaIZy5SFAzwMsfBhHcpYrLWeDHKsJg14AvRlUPUUq9PAj/UF78ts
pGX3JQsG3tUoeEzn/WofE9wPIvadMa2cfevJGNAPAoGAYs7tRSbNq1sZSpcEZQqJ
GMmfGmYHZS5A1c3SDB+1Muzjz2laYiEgGxIuAbRCjvhQVHuiiiBNFmbhcUBGLyYo
tN61aSeTXNVCde87k7lzPtqAxZo+Hu5G1YFMuzIU+G7lZGVORtjgeXmmFYzO4sgj
Y0+c1Qil7gfSX5eIYRFv3e8=
-----END PRIVATE KEY-----
";

const CERT_SHA256_HEX: &str = "7a4ce7045d39279d09220975f2016fdd9257bea4a037ff90f37a68c12b48c686";
const CERT_SHA1_HEX: &str = "c529ce4ea7ef3838da09b19c0ed08ae5826ba789";
const USERNAME: &str = "alice";
const PASSWORD: &str = "s3cret";

struct TestDisplayState {
    size: Mutex<DesktopSize>,
    layout_requests: Mutex<Vec<(u32, u32)>>,
}

struct TestDisplay {
    updates_rx: Option<SharedUpdatesRx>,
    state: Arc<TestDisplayState>,
}

type SharedUpdatesRx = Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<DisplayUpdate>>>;

struct PendingUpdates;

struct SharedUpdates {
    rx: SharedUpdatesRx,
}

#[async_trait]
impl RdpServerDisplayUpdates for PendingUpdates {
    async fn next_update(&mut self) -> ServerResult<Option<DisplayUpdate>> {
        std::future::pending().await
    }
}

#[async_trait]
impl RdpServerDisplayUpdates for SharedUpdates {
    async fn next_update(&mut self) -> ServerResult<Option<DisplayUpdate>> {
        Ok(self.rx.lock().await.recv().await)
    }
}

#[async_trait]
impl RdpServerDisplay for TestDisplay {
    async fn size(&mut self) -> DesktopSize {
        *self.state.size.lock().unwrap()
    }

    async fn updates(
        &mut self,
        _ctx: DisplayContext,
    ) -> ServerResult<Box<dyn RdpServerDisplayUpdates>> {
        Ok(match &self.updates_rx {
            Some(rx) => Box::new(SharedUpdates { rx: Arc::clone(rx) }),
            None => Box::new(PendingUpdates),
        })
    }

    fn request_layout(&mut self, layout: DisplayControlMonitorLayout) {
        self.state
            .layout_requests
            .lock()
            .unwrap()
            .push(layout.desktop_size());
    }
}

#[derive(Debug)]
enum RecordedInput {
    Key(KeyboardEvent),
    Mouse(MouseEvent),
}

struct RecordingInput {
    tx: Option<mpsc::UnboundedSender<RecordedInput>>,
}

impl RdpServerInputHandler for RecordingInput {
    fn keyboard(&mut self, event: KeyboardEvent) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(RecordedInput::Key(event));
        }
    }

    fn mouse(&mut self, event: MouseEvent) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(RecordedInput::Mouse(event));
        }
    }
}

#[derive(Debug, Default)]
struct TestServerClipboardState {
    server_text: Option<String>,
}

#[derive(Debug)]
enum ServerClipboardNotice {
    Ready,
    RemoteFormats(Vec<u32>),
    ReceivedText(String),
}

struct TestClipboardFactory {
    state: Arc<Mutex<TestServerClipboardState>>,
    notice_tx: mpsc::UnboundedSender<ServerClipboardNotice>,
    sender: Option<tokio::sync::mpsc::UnboundedSender<ServerEvent>>,
}

impl CliprdrBackendFactory for TestClipboardFactory {
    fn build_cliprdr_backend(&self) -> Box<dyn CliprdrBackend> {
        Box::new(TestServerClipboardBackend {
            state: Arc::clone(&self.state),
            notice_tx: self.notice_tx.clone(),
            sender: self.sender.clone(),
        })
    }
}

impl ServerEventSender for TestClipboardFactory {
    fn set_sender(&mut self, sender: tokio::sync::mpsc::UnboundedSender<ServerEvent>) {
        self.sender = Some(sender);
    }
}

impl CliprdrServerFactory for TestClipboardFactory {}

#[derive(Debug)]
struct TestServerClipboardBackend {
    state: Arc<Mutex<TestServerClipboardState>>,
    notice_tx: mpsc::UnboundedSender<ServerClipboardNotice>,
    sender: Option<tokio::sync::mpsc::UnboundedSender<ServerEvent>>,
}

ironrdp::core::impl_as_any!(TestServerClipboardBackend);

impl TestServerClipboardBackend {
    fn send_clipboard_message(&self, message: ClipboardMessage) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(ServerEvent::Clipboard(message));
        }
    }
}

impl CliprdrBackend for TestServerClipboardBackend {
    fn temporary_directory(&self) -> &str {
        "."
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
    }

    fn on_ready(&mut self) {
        let _ = self.notice_tx.send(ServerClipboardNotice::Ready);
        if self.state.lock().unwrap().server_text.is_some() {
            self.send_clipboard_message(ClipboardMessage::SendInitiateCopy(vec![
                ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT),
            ]));
        }
    }

    fn on_request_format_list(&mut self) {}

    fn on_process_negotiated_capabilities(
        &mut self,
        _capabilities: ClipboardGeneralCapabilityFlags,
    ) {
    }

    fn on_remote_copy(&mut self, available_formats: &[ClipboardFormat]) {
        let ids: Vec<u32> = available_formats
            .iter()
            .map(|format| format.id().value())
            .collect();
        let has_text = available_formats
            .iter()
            .any(|format| format.id() == ClipboardFormatId::CF_UNICODETEXT);
        let _ = self
            .notice_tx
            .send(ServerClipboardNotice::RemoteFormats(ids));
        if has_text {
            self.send_clipboard_message(ClipboardMessage::SendInitiatePaste(
                ClipboardFormatId::CF_UNICODETEXT,
            ));
        }
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        let response = if request.format == ClipboardFormatId::CF_UNICODETEXT {
            match self.state.lock().unwrap().server_text.clone() {
                Some(text) => OwnedFormatDataResponse::new_unicode_string(&text),
                None => OwnedFormatDataResponse::new_error(),
            }
        } else {
            OwnedFormatDataResponse::new_error()
        };
        self.send_clipboard_message(ClipboardMessage::SendFormatData(response));
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        if response.is_error() {
            return;
        }
        if let Ok(text) = response.to_unicode_string() {
            let _ = self
                .notice_tx
                .send(ServerClipboardNotice::ReceivedText(text));
        }
    }

    fn on_file_contents_request(&mut self, _request: FileContentsRequest) {}

    fn on_file_contents_response(&mut self, _response: FileContentsResponse<'_>) {}

    fn on_lock(&mut self, _data_id: LockDataId) {}

    fn on_unlock(&mut self, _data_id: LockDataId) {}
}

#[derive(Default)]
struct TestGfxState {
    handle: Mutex<Option<GfxServerHandle>>,
    sender: Mutex<Option<mpsc::UnboundedSender<ServerEvent>>>,
    ready: Mutex<bool>,
    frame_acks: Mutex<Vec<u32>>,
}

struct TestGfxHandler {
    state: Arc<TestGfxState>,
}

impl GraphicsPipelineHandler for TestGfxHandler {
    fn capabilities_advertise(&mut self, _pdu: &CapabilitiesAdvertisePdu) {}

    fn on_ready(&mut self, _negotiated: &CapabilitySet) {
        *self.state.ready.lock().unwrap() = true;
    }

    fn on_frame_ack(&mut self, frame_id: u32, _queue_depth: u32, _total_frames_decoded: u32) {
        self.state.frame_acks.lock().unwrap().push(frame_id);
    }
}

struct TestGfxFactory {
    state: Arc<TestGfxState>,
}

impl ServerEventSender for TestGfxFactory {
    fn set_sender(&mut self, sender: mpsc::UnboundedSender<ServerEvent>) {
        *self.state.sender.lock().unwrap() = Some(sender);
    }
}

impl GfxServerFactory for TestGfxFactory {
    fn build_gfx_handler(&self, _ctx: GfxContext) -> Box<dyn GraphicsPipelineHandler> {
        Box::new(TestGfxHandler {
            state: Arc::clone(&self.state),
        })
    }

    fn build_server_with_handle(
        &self,
        _ctx: GfxContext,
    ) -> Option<(GfxDvcBridge, GfxServerHandle)> {
        let server = Arc::new(Mutex::new(GraphicsPipelineServer::new(Box::new(
            TestGfxHandler {
                state: Arc::clone(&self.state),
            },
        ))));
        *self.state.handle.lock().unwrap() = Some(Arc::clone(&server));
        Some((GfxDvcBridge::new(Arc::clone(&server)), server))
    }
}

fn send_gfx_frames(state: &TestGfxState) {
    let handle = state
        .handle
        .lock()
        .unwrap()
        .clone()
        .expect("EGFX server handle should be registered");
    let messages = {
        let mut server = handle.lock().unwrap();
        let channel_id = server.channel_id().expect("EGFX channel should have an id");
        let dvc_messages = server.drain_output();
        encode_dvc_messages(channel_id, dvc_messages, ChannelFlags::SHOW_PROTOCOL)
            .expect("draining EGFX messages should encode")
    };
    let sender = state
        .sender
        .lock()
        .unwrap()
        .clone()
        .expect("server event sender should be registered");
    sender
        .send(ServerEvent::Egfx(EgfxServerMessage::SendMessages {
            messages,
        }))
        .expect("server event channel should be open");
}

async fn wait_for_frame_ack(state: &TestGfxState, frame_id: u32) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        if state.frame_acks.lock().unwrap().contains(&frame_id) {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for EGFX frame ack {frame_id}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn wait_for_egfx_active(session: &mut RdpSession) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while session.egfx_active() != Some(true) {
        let events = tokio::time::timeout_at(deadline, session.next_events())
            .await
            .expect("timed out waiting for EGFX graphics pipeline activation")
            .expect("RDP next_events failed while waiting for EGFX activation");
        for event in events {
            if let RdpSessionEvent::Terminate(reason) = event {
                panic!("RDP session terminated while waiting for EGFX activation: {reason}");
            }
        }
    }
}

fn uncompressed_wire_pixels(offset_x: u16, offset_y: u16, width: u16, height: u16) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(usize::from(width) * usize::from(height) * 4);
    for ly in 0..height {
        for lx in 0..width {
            let r = ((lx + offset_x) * 3) as u8;
            let g = ((ly + offset_y) * 5) as u8;
            pixels.extend_from_slice(&[200, g, r, 0xFF]);
        }
    }
    pixels
}

struct FakeH264Decoder {
    width: u32,
    height: u32,
    payloads: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl H264Decoder for FakeH264Decoder {
    fn decode(&mut self, data: &[u8]) -> DecoderResult<DecodedFrame> {
        self.payloads.lock().unwrap().push(data.to_vec());
        let mut pixels = Vec::with_capacity((self.width * self.height * 4) as usize);
        for y in 0..self.height {
            for x in 0..self.width {
                pixels.extend_from_slice(&[(x & 0xFF) as u8, (y & 0xFF) as u8, 0x5A, 0xFF]);
            }
        }
        Ok(DecodedFrame::new(pixels, self.width, self.height))
    }
}

#[derive(Debug)]
struct TestSoundState {
    transport: RdpsndTransport,
    formats: Vec<AudioFormat>,
    first_wave: Option<(Vec<u8>, u32)>,
    sender: Mutex<Option<mpsc::UnboundedSender<ServerEvent>>>,
    started: Mutex<Vec<(u32, u16, u16)>>,
    confirms: Mutex<Vec<(u8, u16)>>,
    stops: Mutex<u32>,
}

#[derive(Debug)]
struct TestSoundFactory {
    state: Arc<TestSoundState>,
    sender: Option<mpsc::UnboundedSender<ServerEvent>>,
}

impl ServerEventSender for TestSoundFactory {
    fn set_sender(&mut self, sender: mpsc::UnboundedSender<ServerEvent>) {
        *self.state.sender.lock().unwrap() = Some(sender.clone());
        self.sender = Some(sender);
    }
}

impl SoundServerFactory for TestSoundFactory {
    fn build_backend(&self) -> Box<dyn RdpsndServerHandler> {
        Box::new(TestSoundHandler {
            state: Arc::clone(&self.state),
            formats: self.state.formats.clone(),
            sender: self.sender.clone(),
        })
    }

    fn transport(&self) -> RdpsndTransport {
        self.state.transport
    }
}

#[derive(Debug)]
struct TestSoundHandler {
    state: Arc<TestSoundState>,
    formats: Vec<AudioFormat>,
    sender: Option<mpsc::UnboundedSender<ServerEvent>>,
}

impl RdpsndServerHandler for TestSoundHandler {
    fn get_formats(&self) -> &[AudioFormat] {
        &self.formats
    }

    fn choose_format<'a>(
        &mut self,
        common: &'a [NegotiatedFormat],
    ) -> Option<&'a NegotiatedFormat> {
        common.first()
    }

    fn start(&mut self, format: &NegotiatedFormat) -> Result<(), Box<dyn RdpsndError>> {
        let format = format.format();
        self.state.started.lock().unwrap().push((
            format.n_samples_per_sec,
            format.n_channels,
            format.bits_per_sample,
        ));
        if let (Some((data, ts)), Some(sender)) = (&self.state.first_wave, &self.sender) {
            let _ = sender.send(ServerEvent::Rdpsnd(RdpsndServerMessage::Wave(
                data.clone(),
                *ts,
            )));
        }
        Ok(())
    }

    fn stop(&mut self) {
        *self.state.stops.lock().unwrap() += 1;
    }

    fn wave_confirm(&mut self, block_no: u8, timestamp: u16) {
        self.state
            .confirms
            .lock()
            .unwrap()
            .push((block_no, timestamp));
    }
}

fn pcm16_format(channels: u16, sample_rate: u32) -> AudioFormat {
    AudioFormat {
        format: WaveFormat::PCM,
        n_channels: channels,
        n_samples_per_sec: sample_rate,
        n_avg_bytes_per_sec: sample_rate * u32::from(channels) * 2,
        n_block_align: channels * 2,
        bits_per_sample: 16,
        data: None,
    }
}

fn pcm16_bytes(samples: &[i16]) -> Vec<u8> {
    samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect()
}

fn send_server_sound(state: &TestSoundState, message: RdpsndServerMessage) {
    let guard = state.sender.lock().unwrap();
    let sender = guard.as_ref().expect("sound event sender should be set");
    sender
        .send(ServerEvent::Rdpsnd(message))
        .expect("failed to queue server sound event");
}

async fn next_audio_event(session: &mut RdpSession) -> RdpSessionEvent {
    loop {
        let events = tokio::time::timeout(Duration::from_secs(10), session.next_events())
            .await
            .expect("timed out waiting for RDP audio event")
            .expect("RDP next_events failed while waiting for audio");
        for event in events {
            match event {
                RdpSessionEvent::AudioPcm { .. }
                | RdpSessionEvent::AudioVolume { .. }
                | RdpSessionEvent::AudioPitch { .. }
                | RdpSessionEvent::AudioClose => return event,
                RdpSessionEvent::Terminate(reason) => {
                    panic!("RDP session terminated while waiting for audio: {reason}")
                }
                _ => {}
            }
        }
    }
}

async fn wait_for_wave_confirm(state: &TestSoundState) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if !state.confirms.lock().unwrap().is_empty() {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for server RDPSND wave confirm"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[derive(Default)]
struct TestRdpeiState {
    cs_ready: Mutex<Vec<CsReadyPdu>>,
    touch: Mutex<Vec<TouchEventPdu>>,
    pen: Mutex<Vec<PenEventPdu>>,
}

struct TestRdpeiHandler {
    state: Arc<TestRdpeiState>,
}

impl RdpeiHandler for TestRdpeiHandler {
    fn cs_ready(&mut self, pdu: CsReadyPdu) {
        self.state.cs_ready.lock().unwrap().push(pdu);
    }

    fn touch(&mut self, pdu: TouchEventPdu) {
        self.state.touch.lock().unwrap().push(pdu);
    }

    fn pen(&mut self, pdu: PenEventPdu) {
        self.state.pen.lock().unwrap().push(pdu);
    }
}

struct TestRdpeiFactory {
    state: Arc<TestRdpeiState>,
}

impl ServerEventSender for TestRdpeiFactory {
    fn set_sender(&mut self, _sender: mpsc::UnboundedSender<ServerEvent>) {}
}

impl RdpeiServerFactory for TestRdpeiFactory {
    fn build_server(&self) -> RdpeiServer {
        RdpeiServer::new(Box::new(TestRdpeiHandler {
            state: Arc::clone(&self.state),
        }))
        .with_protocol_version(RdpInputProtocolVersion::V300)
    }
}

struct RunningServer {
    addr: SocketAddr,
    handle: RdpServerHandle,
    task: tokio::task::JoinHandle<()>,
    display_state: Arc<TestDisplayState>,
}

impl RunningServer {
    fn stop(self) {
        let _ = self.handle.quit("test finished");
        self.task.abort();
    }
}

fn temp_cert_paths() -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("prdesk-rdp-test-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    std::fs::write(&cert_path, CERT_PEM).unwrap();
    std::fs::write(&key_path, KEY_PEM).unwrap();
    (dir, cert_path, key_path)
}

async fn spawn_rdp_server_inner(
    hybrid: bool,
    updates_rx: Option<mpsc::UnboundedReceiver<DisplayUpdate>>,
    input_tx: Option<mpsc::UnboundedSender<RecordedInput>>,
    clipboard_factory: Option<Box<dyn CliprdrServerFactory>>,
    gfx_factory: Option<Box<dyn GfxServerFactory>>,
    sound_factory: Option<Box<dyn SoundServerFactory>>,
    rdpei_factory: Option<Box<dyn RdpeiServerFactory>>,
) -> RunningServer {
    let (dir, cert_path, key_path) = temp_cert_paths();
    let identity = TlsIdentityCtx::init_from_paths(&cert_path, &key_path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let acceptor = identity.make_acceptor().unwrap();

    let builder = RdpServer::builder().with_addr(SocketAddr::from(([127, 0, 0, 1], 0)));
    let builder = if hybrid {
        builder.with_hybrid(acceptor, identity.pub_key)
    } else {
        builder.with_tls(acceptor)
    };
    let display_state = Arc::new(TestDisplayState {
        size: Mutex::new(DesktopSize {
            width: 1280,
            height: 720,
        }),
        layout_requests: Mutex::new(Vec::new()),
    });
    let updates_rx = updates_rx.map(|rx| Arc::new(tokio::sync::Mutex::new(rx)));
    let mut server = builder
        .with_input_handler(RecordingInput { tx: input_tx })
        .with_display_handler(TestDisplay {
            updates_rx,
            state: Arc::clone(&display_state),
        })
        .with_bitmap_codecs(BitmapCodecs(Vec::new()))
        .with_cliprdr_factory(clipboard_factory)
        .with_gfx_factory(gfx_factory)
        .with_sound_factory(sound_factory)
        .with_rdpei_factory(rdpei_factory)
        .build();

    let handle = server.handle().clone();
    handle
        .set_credentials(Credentials {
            username: USERNAME.to_string(),
            password: PASSWORD.to_string(),
            domain: None,
        })
        .unwrap();
    let task = tokio::task::spawn_local(async move {
        if let Err(err) = server.run().await {
            eprintln!("test RDP server ended with error: {err}");
        }
    });
    let addr = handle
        .local_addr()
        .await
        .unwrap()
        .expect("server should bind an address");
    RunningServer {
        addr,
        handle,
        task,
        display_state,
    }
}

async fn spawn_rdp_server(hybrid: bool) -> RunningServer {
    spawn_rdp_server_inner(hybrid, None, None, None, None, None, None).await
}

async fn spawn_active_rdp_server(
    hybrid: bool,
) -> (
    RunningServer,
    mpsc::UnboundedSender<DisplayUpdate>,
    mpsc::UnboundedReceiver<RecordedInput>,
) {
    let (updates_tx, updates_rx) = mpsc::unbounded_channel();
    let (input_tx, input_rx) = mpsc::unbounded_channel();
    let server = spawn_rdp_server_inner(
        hybrid,
        Some(updates_rx),
        Some(input_tx),
        None,
        None,
        None,
        None,
    )
    .await;
    (server, updates_tx, input_rx)
}

async fn spawn_egfx_rdp_server() -> (RunningServer, Arc<TestGfxState>) {
    let state = Arc::new(TestGfxState::default());
    let factory = TestGfxFactory {
        state: Arc::clone(&state),
    };
    let server =
        spawn_rdp_server_inner(false, None, None, None, Some(Box::new(factory)), None, None).await;
    (server, state)
}

async fn spawn_sound_rdp_server(
    transport: RdpsndTransport,
) -> (RunningServer, Arc<TestSoundState>) {
    let wave_samples: Vec<i16> = vec![0x0102, -2, i16::MAX, i16::MIN, 0, 0x1234];
    let state = Arc::new(TestSoundState {
        transport,
        formats: vec![
            pcm16_format(1, 8_000),
            pcm16_format(2, 48_000),
            pcm16_format(2, 44_100),
        ],
        first_wave: Some((pcm16_bytes(&wave_samples), 0x0001_2345)),
        sender: Mutex::new(None),
        started: Mutex::new(Vec::new()),
        confirms: Mutex::new(Vec::new()),
        stops: Mutex::new(0),
    });
    let factory = TestSoundFactory {
        state: Arc::clone(&state),
        sender: None,
    };
    let server =
        spawn_rdp_server_inner(false, None, None, None, None, Some(Box::new(factory)), None).await;
    (server, state)
}

async fn spawn_rdpei_rdp_server() -> (RunningServer, Arc<TestRdpeiState>) {
    let state = Arc::new(TestRdpeiState::default());
    let factory = TestRdpeiFactory {
        state: Arc::clone(&state),
    };
    let server =
        spawn_rdp_server_inner(false, None, None, None, None, None, Some(Box::new(factory))).await;
    (server, state)
}

fn default_config(addr: SocketAddr) -> RdpConfig {
    let mut cfg =
        RdpConfig::win11_default("127.0.0.1", USERNAME).with_tls_cert_sha256_pin(CERT_SHA256_HEX);
    cfg.port = addr.port();
    cfg.width = 1280;
    cfg.height = 720;
    cfg
}

async fn run_local(fut: impl std::future::Future<Output = ()>) {
    tokio::task::LocalSet::new().run_until(fut).await;
}

#[tokio::test]
async fn tls_pinned_connect_succeeds_and_reports_certificate() {
    run_local(async {
        let server = spawn_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);

        let info = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("pinned TLS connect should succeed");
        assert_eq!(info.tls_server_cert_sha256, CERT_SHA256_HEX);
        assert_eq!(info.tls_server_certificate.sha256, CERT_SHA256_HEX);
        assert_eq!(info.tls_server_certificate.sha1, CERT_SHA1_HEX);
        assert_eq!(info.tls_server_certificate.name, "localhost");
        assert_eq!((info.desktop_width, info.desktop_height), (1280, 720));
        assert!(!info.kerberos_authenticated);
        assert!(session.is_connected());
        assert_eq!(session.negotiated_protocol(), Some(info.selected_protocol));

        // 已连接会话重复 connect 应被拒绝。
        let err = RdpSession::connect(&mut session, PASSWORD)
            .await
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Protocol(_)),
            "unexpected error: {err:?}"
        );
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn tls_pin_mismatch_is_rejected_before_auth() {
    run_local(async {
        let server = spawn_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        cfg.tls_cert_sha256_pins = vec!["00".repeat(32)];
        let mut session = RdpSession::new(cfg);

        let err = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect_err("wrong certificate pin must fail");
        match err {
            CoreError::Auth(message) => {
                assert!(
                    message.contains("certificate SHA-256 mismatch"),
                    "unexpected auth error: {message}"
                );
                assert!(
                    message.contains(CERT_SHA256_HEX),
                    "error should include actual fingerprint"
                );
            }
            other => panic!("expected CoreError::Auth, got {other:?}"),
        }
        assert!(!session.is_connected());
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn tls_without_pin_rejects_untrusted_self_signed_certificate() {
    run_local(async {
        let server = spawn_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        cfg.tls_cert_sha256_pins.clear();
        let mut session = RdpSession::new(cfg);

        let err = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect_err("strict TLS validation must reject self-signed cert without pin");
        match err {
            CoreError::Protocol(message) => {
                assert!(
                    message.contains(CERT_SHA256_HEX),
                    "strict TLS error should suggest TOFU fingerprint: {message}"
                );
                assert!(
                    message.contains(CERT_SHA1_HEX) && message.contains("localhost"),
                    "strict TLS error should include SHA-1 and subject CN: {message}"
                );
            }
            other => panic!("expected CoreError::Protocol, got {other:?}"),
        }
        assert!(!session.is_connected());
        assert_eq!(session.last_end_reason(), Some(&RdpEndReason::Tls));
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn hybrid_nla_connect_succeeds_with_pinned_certificate() {
    run_local(async {
        let server = spawn_rdp_server(true).await;
        let cfg = default_config(server.addr);
        assert!(cfg.enable_nla);
        let mut session = RdpSession::new(cfg);

        let info = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(20))
            .await
            .expect("pinned hybrid NLA connect should succeed");
        assert_eq!(info.tls_server_cert_sha256, CERT_SHA256_HEX);
        assert_eq!((info.desktop_width, info.desktop_height), (1280, 720));
        use pr_rdp::ironrdp::pdu::nego::SecurityProtocol;
        assert!(
            info.selected_protocol
                .intersects(SecurityProtocol::HYBRID | SecurityProtocol::HYBRID_EX),
            "server should select HYBRID/HYBRID_EX, got {:?}",
            info.selected_protocol
        );
        assert!(!info.kerberos_authenticated);
        assert_eq!(
            session
                .connection_info()
                .map(|i| i.tls_server_cert_sha256.as_str()),
            Some(CERT_SHA256_HEX)
        );
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn hybrid_nla_wrong_password_is_rejected() {
    run_local(async {
        let server = spawn_rdp_server(true).await;
        let cfg = default_config(server.addr);
        let mut session = RdpSession::new(cfg);

        let err = session
            .connect_with_timeout("definitely-wrong", Duration::from_secs(20))
            .await
            .expect_err("wrong password must be rejected by CredSSP");
        assert!(
            matches!(err, CoreError::Auth(_)),
            "expected CoreError::Auth, got {err:?}"
        );
        assert!(!session.is_connected());
        assert_eq!(session.last_end_reason(), Some(&RdpEndReason::Login));
        server.stop();
    })
    .await;
}

async fn wait_for_graphics_update(session: &mut RdpSession) -> RdpRect {
    loop {
        let events = tokio::time::timeout(Duration::from_secs(5), session.next_events())
            .await
            .expect("timed out waiting for RDP graphics update")
            .expect("RDP next_events failed");
        for event in events {
            match event {
                RdpSessionEvent::GraphicsUpdate { region } => return region,
                RdpSessionEvent::Terminate(reason) => {
                    panic!("RDP session terminated while waiting for graphics: {reason}")
                }
                _ => {}
            }
        }
    }
}

async fn next_record(input_rx: &mut mpsc::UnboundedReceiver<RecordedInput>) -> RecordedInput {
    tokio::time::timeout(Duration::from_secs(5), input_rx.recv())
        .await
        .expect("timed out waiting for server input event")
        .expect("server input channel closed")
}

#[tokio::test]
async fn active_session_receives_bitmap_update_into_framebuffer() {
    run_local(async {
        let (server, updates_tx, _input_rx) = spawn_active_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);

        let info = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("pinned TLS active-stage connect should succeed");
        assert_eq!((info.desktop_width, info.desktop_height), (1280, 720));
        assert_eq!(session.framebuffer_dimensions(), Some((1280, 720)));
        assert!(session.framebuffer().is_some());
        assert!(session.supports_fastpath_input());

        let pixels: Vec<u8> = (0..16u8)
            .flat_map(|i| [i.wrapping_mul(10), i.wrapping_mul(5) + 1, 200 - i, 255])
            .collect();
        updates_tx
            .send(DisplayUpdate::Bitmap(BitmapUpdate {
                x: 10,
                y: 20,
                width: NonZeroU16::new(4).unwrap(),
                height: NonZeroU16::new(4).unwrap(),
                format: PixelFormat::RgbA32,
                data: pixels.clone().into(),
                stride: NonZeroUsize::new(16).unwrap(),
            }))
            .unwrap();

        let region = wait_for_graphics_update(&mut session).await;
        assert_eq!(
            (region.left, region.top, region.right, region.bottom),
            (10, 20, 13, 23)
        );
        assert_eq!((region.width(), region.height()), (4, 4));

        let fb = session.framebuffer().expect("framebuffer should exist");
        let stride = 1280usize * 4;
        for row in 0..4usize {
            for col in 0..4usize {
                let src = (row * 4 + col) * 4;
                let dst = (20 + row) * stride + (10 + col) * 4;
                assert_eq!(
                    &fb[dst..dst + 4],
                    &pixels[src..src + 4],
                    "pixel ({col}, {row}) mismatch"
                );
            }
        }
        assert!(session.is_connected());
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn active_session_forwards_pointer_and_keyboard_input() {
    run_local(async {
        let (server, _updates_tx, mut input_rx) = spawn_active_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);
        session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("pinned TLS active-stage connect should succeed");
        assert!(session.supports_fastpath_input());

        session
            .send_input(&InputEvent::PointerMove { x: 100, y: 200 })
            .await
            .unwrap();
        session
            .send_input(&InputEvent::PointerButton {
                button: 0,
                pressed: true,
                x: 120,
                y: 220,
            })
            .await
            .unwrap();
        session
            .send_input(&InputEvent::PointerButton {
                button: 0,
                pressed: false,
                x: 120,
                y: 220,
            })
            .await
            .unwrap();
        session
            .send_input(&InputEvent::Scroll { dx: 0, dy: -1 })
            .await
            .unwrap();
        session
            .send_input(&InputEvent::Key {
                keysym: 0xFFE3,
                keycode: 0,
                pressed: true,
            })
            .await
            .unwrap();
        session
            .send_input(&InputEvent::Key {
                keysym: 0xFF53,
                keycode: 0,
                pressed: true,
            })
            .await
            .unwrap();
        session
            .send_input(&InputEvent::Key {
                keysym: 0xFF53,
                keycode: 0,
                pressed: false,
            })
            .await
            .unwrap();
        session
            .send_input(&InputEvent::Key {
                keysym: 0xFFE3,
                keycode: 0,
                pressed: false,
            })
            .await
            .unwrap();

        match next_record(&mut input_rx).await {
            RecordedInput::Mouse(MouseEvent::Move { x, y }) => {
                assert_eq!((x, y), (100, 200));
            }
            other => panic!("expected first mouse move, got {other:?}"),
        }
        match next_record(&mut input_rx).await {
            RecordedInput::Mouse(MouseEvent::Move { x, y }) => {
                assert_eq!((x, y), (120, 220));
            }
            other => panic!("expected button mouse move, got {other:?}"),
        }
        match next_record(&mut input_rx).await {
            RecordedInput::Mouse(MouseEvent::Button {
                x,
                y,
                button,
                pressed,
            }) => {
                assert_eq!((x, y), (120, 220));
                assert_eq!(button, ServerMouseButton::Left);
                assert!(pressed);
            }
            other => panic!("expected left button press, got {other:?}"),
        }
        match next_record(&mut input_rx).await {
            RecordedInput::Mouse(MouseEvent::Button {
                x,
                y,
                button,
                pressed,
            }) => {
                assert_eq!((x, y), (120, 220));
                assert_eq!(button, ServerMouseButton::Left);
                assert!(!pressed);
            }
            other => panic!("expected left button release, got {other:?}"),
        }
        match next_record(&mut input_rx).await {
            RecordedInput::Mouse(MouseEvent::VerticalScroll { value }) => {
                assert_eq!(value, 1);
            }
            other => panic!("expected vertical scroll, got {other:?}"),
        }
        match next_record(&mut input_rx).await {
            RecordedInput::Key(KeyboardEvent::Pressed {
                code,
                extended,
                extended1,
            }) => {
                assert_eq!((code, extended, extended1), (0x1D, false, false));
            }
            other => panic!("expected Ctrl press, got {other:?}"),
        }
        match next_record(&mut input_rx).await {
            RecordedInput::Key(KeyboardEvent::Pressed {
                code,
                extended,
                extended1,
            }) => {
                assert_eq!((code, extended, extended1), (0x4D, true, false));
            }
            other => panic!("expected Right arrow press, got {other:?}"),
        }
        match next_record(&mut input_rx).await {
            RecordedInput::Key(KeyboardEvent::Released {
                code,
                extended,
                extended1,
            }) => {
                assert_eq!((code, extended, extended1), (0x4D, true, false));
            }
            other => panic!("expected Right arrow release, got {other:?}"),
        }
        match next_record(&mut input_rx).await {
            RecordedInput::Key(KeyboardEvent::Released {
                code,
                extended,
                extended1,
            }) => {
                assert_eq!((code, extended, extended1), (0x1D, false, false));
            }
            other => panic!("expected Ctrl release, got {other:?}"),
        }

        assert!(input_rx.try_recv().is_err());
        session.release_all_input().await.unwrap();
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn active_session_exchanges_unicode_clipboard_text() {
    run_local(async {
        let state = Arc::new(Mutex::new(TestServerClipboardState {
            server_text: Some("来自服务端的剪贴板文本".to_owned()),
        }));
        let (notice_tx, mut notice_rx) = mpsc::unbounded_channel();
        let factory = TestClipboardFactory {
            state: Arc::clone(&state),
            notice_tx,
            sender: None,
        };
        let server =
            spawn_rdp_server_inner(false, None, None, Some(Box::new(factory)), None, None, None)
                .await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        cfg.enable_clipboard = true;
        let mut session = RdpSession::new(cfg);
        session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("pinned TLS clipboard session should connect");

        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut server_text = None;
        while server_text.is_none() {
            let events = tokio::time::timeout_at(deadline, session.next_events())
                .await
                .expect("timed out waiting for server clipboard text")
                .expect("RDP next_events failed");
            for event in events {
                match event {
                    RdpSessionEvent::ClipboardText { text } => server_text = Some(text),
                    RdpSessionEvent::Terminate(reason) => {
                        panic!("RDP session terminated during clipboard exchange: {reason}")
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(
            server_text.as_deref(),
            Some("来自服务端的剪贴板文本"),
            "client should decode UTF-16 clipboard text from the server"
        );
        let mut server_ready = false;
        let mut remote_formats = Vec::new();
        while let Ok(notice) = notice_rx.try_recv() {
            match notice {
                ServerClipboardNotice::Ready => server_ready = true,
                ServerClipboardNotice::RemoteFormats(ids) => remote_formats.extend(ids),
                ServerClipboardNotice::ReceivedText(_) => {}
            }
        }
        assert!(server_ready, "server clipboard channel should become ready");

        session
            .set_local_clipboard_text("来自客户端的剪贴板文本")
            .await
            .expect("setting local clipboard text should send CLIPRDR FormatList");

        let received = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                tokio::select! {
                    notice = notice_rx.recv() => {
                        match notice.expect("clipboard notice channel closed") {
                            ServerClipboardNotice::ReceivedText(text) => break text,
                            ServerClipboardNotice::Ready => {}
                            ServerClipboardNotice::RemoteFormats(ids) => remote_formats.extend(ids),
                        }
                    }
                    events = session.next_events() => {
                        for event in events.expect("RDP next_events failed") {
                            if let RdpSessionEvent::Terminate(reason) = event {
                                panic!("RDP session terminated during clipboard upload: {reason}");
                            }
                        }
                    }
                }
            }
        })
        .await
        .expect("timed out waiting for server to receive client clipboard text");
        assert_eq!(received, "来自客户端的剪贴板文本");
        assert!(
            remote_formats.contains(&ClipboardFormatId::CF_UNICODETEXT.value()),
            "client should advertise CF_UNICODETEXT, got {remote_formats:?}"
        );
        server.stop();
    })
    .await;
}

async fn wait_for_display_control_ready(session: &mut RdpSession) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while session.display_control_ready() != Some(true) {
        let events = tokio::time::timeout_at(deadline, session.next_events())
            .await
            .expect("timed out waiting for Display Control channel readiness")
            .expect("RDP next_events failed while waiting for Display Control");
        for event in events {
            if let RdpSessionEvent::Terminate(reason) = event {
                panic!("RDP session terminated while waiting for Display Control: {reason}");
            }
        }
    }
}

#[tokio::test]
async fn active_session_sends_display_control_resize_request() {
    run_local(async {
        let (server, _updates_tx, _input_rx) = spawn_active_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);
        session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("pinned TLS active-stage connect should succeed");

        wait_for_display_control_ready(&mut session).await;
        assert_eq!(session.display_control_ready(), Some(true));

        session
            .resize(1600, 900)
            .await
            .expect("DISP resize request should be written to the Display Control channel");

        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let requested = server.display_state.layout_requests.lock().unwrap().clone();
            if requested.contains(&(1600, 900)) {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for server DISP request, got {requested:?}"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        assert!(
            session.resize(0, 900).await.is_err(),
            "zero width must be rejected"
        );
        assert!(
            session.resize(100, 900).await.is_err(),
            "out-of-range width must be rejected by DISP validation"
        );
        assert_eq!(session.framebuffer_dimensions(), Some((1280, 720)));
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn active_session_reactivates_on_server_display_resize() {
    run_local(async {
        let (server, updates_tx, mut input_rx) = spawn_active_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);
        let info = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("pinned TLS active-stage connect should succeed");
        assert_eq!((info.desktop_width, info.desktop_height), (1280, 720));
        assert_eq!(session.framebuffer_dimensions(), Some((1280, 720)));

        let new_size = DesktopSize {
            width: 1600,
            height: 900,
        };
        *server.display_state.size.lock().unwrap() = new_size;
        updates_tx
            .send(DisplayUpdate::Resize(new_size))
            .expect("server update channel should be open");

        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let mut resized = None;
        while resized.is_none() {
            let events = tokio::time::timeout_at(deadline, session.next_events())
                .await
                .expect("timed out waiting for RDP Deactivation-Reactivation")
                .expect("RDP next_events failed during reactivation");
            for event in events {
                match event {
                    RdpSessionEvent::DesktopResized { width, height } => {
                        resized = Some((width, height));
                    }
                    RdpSessionEvent::Terminate(reason) => {
                        panic!("RDP session terminated during reactivation: {reason}")
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(resized, Some((1600, 900)));
        assert_eq!(
            session.framebuffer_dimensions(),
            Some((1600, 900)),
            "framebuffer should switch to the reactivated desktop size"
        );
        assert_eq!(session.framebuffer().map(<[u8]>::len), Some(1600 * 900 * 4));
        assert_eq!(
            session
                .connection_info()
                .map(|info| (info.desktop_width, info.desktop_height)),
            Some((1600, 900))
        );
        assert_eq!(
            (session.config().width, session.config().height),
            (1600, 900)
        );
        assert!(session.supports_fastpath_input());

        let pixels: Vec<u8> = (0..4u8)
            .flat_map(|i| [i.wrapping_mul(40), i.wrapping_mul(30), 60 + i, 255])
            .collect();
        updates_tx
            .send(DisplayUpdate::Bitmap(BitmapUpdate {
                x: 1590,
                y: 890,
                width: NonZeroU16::new(2).unwrap(),
                height: NonZeroU16::new(2).unwrap(),
                format: PixelFormat::RgbA32,
                data: pixels.clone().into(),
                stride: NonZeroUsize::new(8).unwrap(),
            }))
            .expect("server update channel should be open after reactivation");

        let region = wait_for_graphics_update(&mut session).await;
        assert_eq!(
            (region.left, region.top, region.right, region.bottom),
            (1590, 890, 1591, 891)
        );
        let fb = session.framebuffer().expect("framebuffer should exist");
        let stride = 1600usize * 4;
        for row in 0..2usize {
            for col in 0..2usize {
                let src = (row * 2 + col) * 4;
                let dst = (890 + row) * stride + (1590 + col) * 4;
                assert_eq!(
                    &fb[dst..dst + 4],
                    &pixels[src..src + 4],
                    "reactivated framebuffer pixel ({col}, {row}) mismatch"
                );
            }
        }

        session
            .send_input(&InputEvent::PointerMove { x: 1500, y: 800 })
            .await
            .expect("input should be forwarded after reactivation");
        match next_record(&mut input_rx).await {
            RecordedInput::Mouse(MouseEvent::Move { x, y }) => {
                assert_eq!((x, y), (1500, 800));
            }
            other => panic!("expected pointer move after reactivation, got {other:?}"),
        }

        server.stop();
    })
    .await;
}

#[tokio::test]
async fn active_session_composites_egfx_uncompressed_surface_updates() {
    run_local(async {
        let (server, gfx_state) = spawn_egfx_rdp_server().await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);
        session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("pinned TLS EGFX session should connect");

        wait_for_egfx_active(&mut session).await;
        assert_eq!(session.egfx_active(), Some(true));
        assert_eq!(session.egfx_total_frames_decoded(), Some(0));

        let (surface_id, first_frame) = {
            let handle = gfx_state
                .handle
                .lock()
                .unwrap()
                .clone()
                .expect("EGFX server handle should exist");
            let mut gfx = handle.lock().unwrap();
            assert!(gfx.is_ready(), "EGFX server should be ready");
            let surface_id = gfx
                .create_surface(1280, 720)
                .expect("surface should be created");
            assert!(gfx.map_surface_to_output(surface_id, 0, 0));
            let frame_id = gfx
                .try_send_uncompressed_region(
                    surface_id,
                    &uncompressed_wire_pixels(0, 0, 32, 24),
                    ExclusiveRectangle {
                        left: 16,
                        top: 16,
                        right: 48,
                        bottom: 40,
                    },
                    123,
                )
                .expect("uncompressed EGFX frame should be accepted");
            (surface_id, frame_id)
        };
        send_gfx_frames(&gfx_state);

        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut graphics_region = None;
        let mut completed_frame = None;
        while graphics_region.is_none() || completed_frame.is_none() {
            let events = tokio::time::timeout_at(deadline, session.next_events())
                .await
                .expect("timed out waiting for EGFX frame completion")
                .expect("RDP next_events failed during EGFX frame");
            for event in events {
                match event {
                    RdpSessionEvent::GraphicsUpdate { region } => graphics_region = Some(region),
                    RdpSessionEvent::EgfxFrameComplete { frame_id } => {
                        completed_frame = Some(frame_id);
                    }
                    RdpSessionEvent::Terminate(reason) => {
                        panic!("RDP session terminated during EGFX frame: {reason}")
                    }
                    _ => {}
                }
            }
        }
        let first_region = graphics_region.expect("first graphics update should be emitted");
        assert_eq!(
            (
                first_region.left,
                first_region.top,
                first_region.right,
                first_region.bottom
            ),
            (0, 0, 1279, 719),
            "ResetGraphics before the first EGFX frame widens the update to the full desktop"
        );
        assert_eq!(completed_frame, Some(first_frame));
        assert_eq!(session.egfx_total_frames_decoded(), Some(1));
        let fb = session.framebuffer().expect("framebuffer should exist");
        let stride = 1280usize * 4;
        for ly in 0..24usize {
            for lx in 0..32usize {
                let dst = (16 + ly) * stride + (16 + lx) * 4;
                let expected = [(lx * 3) as u8, (ly * 5) as u8, 200, 0xFF];
                assert_eq!(
                    &fb[dst..dst + 4],
                    &expected,
                    "EGFX uncompressed pixel ({lx}, {ly}) mismatch"
                );
            }
        }
        assert_eq!(
            &fb[0..4],
            &[0, 0, 0, 0],
            "pixels outside the EGFX region should stay untouched"
        );
        wait_for_frame_ack(&gfx_state, first_frame).await;

        let second_frame = {
            let handle = gfx_state
                .handle
                .lock()
                .unwrap()
                .clone()
                .expect("EGFX server handle should exist");
            let mut gfx = handle.lock().unwrap();
            gfx.try_send_uncompressed_region(
                surface_id,
                &uncompressed_wire_pixels(7, 11, 20, 10),
                ExclusiveRectangle {
                    left: 100,
                    top: 100,
                    right: 120,
                    bottom: 110,
                },
                124,
            )
            .expect("second uncompressed EGFX frame should be accepted")
        };
        send_gfx_frames(&gfx_state);

        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut graphics_region = None;
        let mut completed_frame = None;
        while graphics_region.is_none() || completed_frame.is_none() {
            let events = tokio::time::timeout_at(deadline, session.next_events())
                .await
                .expect("timed out waiting for second EGFX frame completion")
                .expect("RDP next_events failed during second EGFX frame");
            for event in events {
                match event {
                    RdpSessionEvent::GraphicsUpdate { region } => graphics_region = Some(region),
                    RdpSessionEvent::EgfxFrameComplete { frame_id } => {
                        completed_frame = Some(frame_id);
                    }
                    RdpSessionEvent::Terminate(reason) => {
                        panic!("RDP session terminated during second EGFX frame: {reason}")
                    }
                    _ => {}
                }
            }
        }
        let region = graphics_region.expect("second graphics update should be emitted");
        assert_eq!(
            (region.left, region.top, region.right, region.bottom),
            (100, 100, 119, 109)
        );
        assert_eq!(completed_frame, Some(second_frame));
        assert_eq!(session.egfx_total_frames_decoded(), Some(2));

        let fb = session.framebuffer().expect("framebuffer should exist");
        for ly in 0..10usize {
            for lx in 0..20usize {
                let dst = (100 + ly) * stride + (100 + lx) * 4;
                let expected = [((lx + 7) * 3) as u8, ((ly + 11) * 5) as u8, 200, 0xFF];
                assert_eq!(
                    &fb[dst..dst + 4],
                    &expected,
                    "second EGFX uncompressed pixel ({lx}, {ly}) mismatch"
                );
            }
        }
        let first_pixel = 16 * stride + 16 * 4;
        assert_eq!(
            &fb[first_pixel..first_pixel + 4],
            &[0, 0, 200, 0xFF],
            "first region should remain intact after the second frame"
        );
        wait_for_frame_ack(&gfx_state, second_frame).await;
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn active_session_decodes_egfx_avc420_via_injected_h264_decoder() {
    run_local(async {
        let (server, gfx_state) = spawn_egfx_rdp_server().await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let payloads = Arc::new(Mutex::new(Vec::new()));
        let factory_payloads = Arc::clone(&payloads);
        let mut session =
            RdpSession::new(cfg).with_egfx_h264_decoder_factory(Arc::new(move || {
                Box::new(FakeH264Decoder {
                    width: 1280,
                    height: 720,
                    payloads: Arc::clone(&factory_payloads),
                }) as Box<dyn H264Decoder>
            }));
        session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("pinned TLS EGFX AVC420 session should connect");

        wait_for_egfx_active(&mut session).await;
        assert_eq!(session.egfx_active(), Some(true));

        let payload = b"opaque-h264-payload";
        let (frame_id, surface_id) = {
            let handle = gfx_state
                .handle
                .lock()
                .unwrap()
                .clone()
                .expect("EGFX server handle should exist");
            let mut gfx = handle.lock().unwrap();
            assert!(gfx.is_ready(), "EGFX server should be ready");
            assert!(
                gfx.supports_avc420(),
                "server should negotiate AVC420 when the client provides a decoder"
            );
            let surface_id = gfx
                .create_surface(1280, 720)
                .expect("surface should be created");
            assert!(gfx.map_surface_to_output(surface_id, 0, 0));
            let frame_id = gfx
                .try_send_avc420_frame(
                    surface_id,
                    payload,
                    &[Avc420Region::full_frame(1280, 720, 22)],
                    456,
                )
                .expect("AVC420 frame should be accepted");
            (frame_id, surface_id)
        };
        send_gfx_frames(&gfx_state);

        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut graphics_region = None;
        let mut completed_frame = None;
        while graphics_region.is_none() || completed_frame.is_none() {
            let events = tokio::time::timeout_at(deadline, session.next_events())
                .await
                .expect("timed out waiting for AVC420 frame completion")
                .expect("RDP next_events failed during AVC420 frame");
            for event in events {
                match event {
                    RdpSessionEvent::GraphicsUpdate { region } => graphics_region = Some(region),
                    RdpSessionEvent::EgfxFrameComplete { frame_id } => {
                        completed_frame = Some(frame_id);
                    }
                    RdpSessionEvent::Terminate(reason) => {
                        panic!("RDP session terminated during AVC420 frame: {reason}")
                    }
                    _ => {}
                }
            }
        }
        let region = graphics_region.expect("graphics update should be emitted");
        assert_eq!(
            (region.left, region.top, region.right, region.bottom),
            (0, 0, 1279, 719)
        );
        assert_eq!(completed_frame, Some(frame_id));
        assert_eq!(session.egfx_total_frames_decoded(), Some(1));
        assert_eq!(
            payloads.lock().unwrap().as_slice(),
            &[payload.to_vec()],
            "fake decoder should receive the AVC420 payload from the server"
        );

        let fb = session.framebuffer().expect("framebuffer should exist");
        let stride = 1280usize * 4;
        for &(x, y) in &[(0usize, 0usize), (100, 50), (1279, 719)] {
            let dst = y * stride + x * 4;
            let expected = [(x & 0xFF) as u8, (y & 0xFF) as u8, 0x5A, 0xFF];
            assert_eq!(
                &fb[dst..dst + 4],
                &expected,
                "AVC420 decoded pixel ({x}, {y}) mismatch"
            );
        }
        wait_for_frame_ack(&gfx_state, frame_id).await;
        let polls = session
            .poll_egfx_decoder()
            .await
            .expect("polling the synchronous EGFX decoder should succeed");
        assert!(
            polls.is_empty(),
            "synchronous decoder should leave no pending output"
        );
        let _ = surface_id;
        server.stop();
    })
    .await;
}

async fn exercise_audio_playback(transport: RdpsndTransport) {
    let (server, state) = spawn_sound_rdp_server(transport).await;
    let mut cfg = default_config(server.addr);
    cfg.enable_nla = false;
    cfg.enable_audio = true;
    let mut session = RdpSession::new(cfg);
    session
        .connect_with_timeout(PASSWORD, Duration::from_secs(15))
        .await
        .expect("pinned TLS audio session should connect");

    let event = next_audio_event(&mut session).await;
    let expected_samples = [0x0102, -2, i16::MAX, i16::MIN, 0, 0x1234];
    match event {
        RdpSessionEvent::AudioPcm {
            sample_rate,
            channels,
            timestamp,
            pcm,
        } => {
            assert_eq!((sample_rate, channels), (48_000, 2));
            assert_eq!(timestamp, 0x0001_2345);
            assert_eq!(pcm, expected_samples);
        }
        other => panic!("expected first RDP audio PCM event, got {other:?}"),
    }
    assert_eq!(
        session.audio_format(),
        Some(RdpAudioFormat {
            sample_rate: 48_000,
            channels: 2,
        })
    );
    assert_eq!(session.audio_decoded_chunks(), 1);
    assert_eq!(
        *state.started.lock().unwrap(),
        vec![(48_000, 2, 16)],
        "server should negotiate the first common PCM format"
    );
    wait_for_wave_confirm(&state).await;
    let confirms = state.confirms.lock().unwrap().clone();
    assert_eq!(confirms.len(), 1, "expected one wave confirm: {confirms:?}");
    assert_eq!(confirms[0].0, 0, "first wave should use block number 0");

    send_server_sound(
        &state,
        RdpsndServerMessage::SetVolume {
            left: 0x1234,
            right: 0x5678,
        },
    );
    let event = next_audio_event(&mut session).await;
    assert!(
        matches!(
            event,
            RdpSessionEvent::AudioVolume {
                left: 0x1234,
                right: 0x5678
            }
        ),
        "expected audio volume event, got {event:?}"
    );

    send_server_sound(&state, RdpsndServerMessage::Close);
    let event = next_audio_event(&mut session).await;
    assert!(
        matches!(event, RdpSessionEvent::AudioClose),
        "expected audio close event, got {event:?}"
    );
    server.stop();
}

#[tokio::test]
async fn active_session_decodes_static_rdpsnd_audio() {
    run_local(exercise_audio_playback(RdpsndTransport::Static)).await;
}

#[tokio::test]
async fn active_session_decodes_dynamic_audio_playback_channel() {
    run_local(exercise_audio_playback(RdpsndTransport::Dynamic)).await;
}

async fn wait_for_rdpei_ready(session: &mut RdpSession) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let state = session.rdpei_state();
        if state.available && state.ready && state.touch {
            assert!(state.pen, "V300 RDPEI channel should allow pen input");
            assert!(!state.multipen);
            assert!(!state.suspended);
            return;
        }
        tokio::time::timeout_at(deadline, session.next_events())
            .await
            .expect("timed out waiting for RDPEI channel readiness")
            .expect("next_events failed while waiting for RDPEI");
    }
}

async fn wait_for_server_rdpei(
    state: &TestRdpeiState,
    predicate: impl Fn(&TestRdpeiState) -> bool,
) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate(state) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for RDPEI PDU on server"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn rdpei_touch_events_and_release_reach_server() {
    run_local(async {
        let (server, state) = spawn_rdpei_rdp_server().await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);
        session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("connect with RDPEI channel enabled");
        wait_for_rdpei_ready(&mut session).await;

        wait_for_server_rdpei(&state, |s| !s.cs_ready.lock().unwrap().is_empty()).await;
        {
            let ready = state.cs_ready.lock().unwrap();
            assert_eq!(ready[0].max_touch_contacts, 10);
            assert_eq!(ready[0].protocol_version, RdpInputProtocolVersion::V300);
        }

        session
            .send_touch_event(&[RdpTouchEvent {
                id: 1,
                phase: RdpContactPhase::Down,
                x: 100,
                y: 200,
            }])
            .await
            .expect("send touch down");
        wait_for_server_rdpei(&state, |s| s.touch.lock().unwrap().len() == 1).await;
        {
            let pdus = state.touch.lock().unwrap();
            let contacts = &pdus[0].frames[0].contacts;
            assert_eq!(contacts.len(), 1);
            assert_eq!(contacts[0].contact_id, 1);
            assert_eq!((contacts[0].x, contacts[0].y), (100, 200));
            assert_eq!(
                contacts[0].contact_flags,
                TouchContactFlags::DOWN | TouchContactFlags::INRANGE | TouchContactFlags::INCONTACT
            );
        }

        // 第二个接触按下时，未变化的第一根手指应被重述为 UPDATE|INRANGE|INCONTACT。
        session
            .send_touch_event(&[RdpTouchEvent {
                id: 2,
                phase: RdpContactPhase::Down,
                x: 300,
                y: 400,
            }])
            .await
            .expect("send second touch down");
        wait_for_server_rdpei(&state, |s| s.touch.lock().unwrap().len() == 2).await;
        {
            let pdus = state.touch.lock().unwrap();
            let contacts = &pdus[1].frames[0].contacts;
            assert_eq!(contacts.len(), 2);
            let first = contacts.iter().find(|c| c.contact_id == 1).unwrap();
            assert_eq!((first.x, first.y), (100, 200));
            assert_eq!(
                first.contact_flags,
                TouchContactFlags::UPDATE
                    | TouchContactFlags::INRANGE
                    | TouchContactFlags::INCONTACT
            );
            let second = contacts.iter().find(|c| c.contact_id == 2).unwrap();
            assert_eq!((second.x, second.y), (300, 400));
            assert_eq!(
                second.contact_flags,
                TouchContactFlags::DOWN | TouchContactFlags::INRANGE | TouchContactFlags::INCONTACT
            );
        }

        // Up 使用该接触最后记录的位置（忽略事件中的 999,999）。
        session
            .send_touch_event(&[RdpTouchEvent {
                id: 1,
                phase: RdpContactPhase::Up,
                x: 999,
                y: 999,
            }])
            .await
            .expect("send touch up");
        wait_for_server_rdpei(&state, |s| s.touch.lock().unwrap().len() == 3).await;
        {
            let pdus = state.touch.lock().unwrap();
            let contacts = &pdus[2].frames[0].contacts;
            assert_eq!(contacts.len(), 2);
            let first = contacts.iter().find(|c| c.contact_id == 1).unwrap();
            assert_eq!((first.x, first.y), (100, 200));
            assert_eq!(first.contact_flags, TouchContactFlags::UP);
            let second = contacts.iter().find(|c| c.contact_id == 2).unwrap();
            assert_eq!(
                second.contact_flags,
                TouchContactFlags::UPDATE
                    | TouchContactFlags::INRANGE
                    | TouchContactFlags::INCONTACT
            );
        }

        // Cancel 结束第二根手指。
        session
            .send_touch_event(&[RdpTouchEvent {
                id: 2,
                phase: RdpContactPhase::Cancel,
                x: 0,
                y: 0,
            }])
            .await
            .expect("send touch cancel");
        wait_for_server_rdpei(&state, |s| s.touch.lock().unwrap().len() == 4).await;
        {
            let pdus = state.touch.lock().unwrap();
            let contacts = &pdus[3].frames[0].contacts;
            assert_eq!(contacts.len(), 1);
            assert_eq!(contacts[0].contact_id, 2);
            assert_eq!((contacts[0].x, contacts[0].y), (300, 400));
            assert_eq!(
                contacts[0].contact_flags,
                TouchContactFlags::UP | TouchContactFlags::CANCELED
            );
        }

        // Hover 下接触不处于 INCONTACT，抬起时以 UPDATE 结束。
        session
            .send_touch_event(&[RdpTouchEvent {
                id: 3,
                phase: RdpContactPhase::Hover,
                x: 500,
                y: 600,
            }])
            .await
            .expect("send hover");
        wait_for_server_rdpei(&state, |s| s.touch.lock().unwrap().len() == 5).await;
        {
            let pdus = state.touch.lock().unwrap();
            let contacts = &pdus[4].frames[0].contacts;
            assert_eq!(contacts.len(), 1);
            assert_eq!(
                contacts[0].contact_flags,
                TouchContactFlags::UPDATE | TouchContactFlags::INRANGE
            );
        }
        session
            .send_touch_event(&[RdpTouchEvent {
                id: 3,
                phase: RdpContactPhase::Up,
                x: 501,
                y: 601,
            }])
            .await
            .expect("send hover up");
        wait_for_server_rdpei(&state, |s| s.touch.lock().unwrap().len() == 6).await;
        {
            let pdus = state.touch.lock().unwrap();
            let contacts = &pdus[5].frames[0].contacts;
            assert_eq!(contacts.len(), 1);
            assert_eq!(contacts[0].contact_flags, TouchContactFlags::UPDATE);
        }

        // release_all_input 取消仍在进行的接触。
        session
            .send_touch_event(&[RdpTouchEvent {
                id: 5,
                phase: RdpContactPhase::Down,
                x: 700,
                y: 800,
            }])
            .await
            .expect("send touch down before release");
        wait_for_server_rdpei(&state, |s| s.touch.lock().unwrap().len() == 7).await;
        session
            .release_all_input()
            .await
            .expect("release all input should cancel active contacts");
        wait_for_server_rdpei(&state, |s| s.touch.lock().unwrap().len() == 8).await;
        {
            let pdus = state.touch.lock().unwrap();
            let contacts = &pdus[7].frames[0].contacts;
            assert_eq!(contacts.len(), 1);
            assert_eq!(contacts[0].contact_id, 5);
            assert_eq!((contacts[0].x, contacts[0].y), (700, 800));
            assert_eq!(
                contacts[0].contact_flags,
                TouchContactFlags::UP | TouchContactFlags::CANCELED
            );
        }
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn rdpei_pen_events_reach_server() {
    run_local(async {
        let (server, state) = spawn_rdpei_rdp_server().await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);
        session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("connect with RDPEI pen support");
        wait_for_rdpei_ready(&mut session).await;

        session
            .send_pen_event(&RdpPenEvent {
                phase: RdpContactPhase::Down,
                x: 10,
                y: 20,
                pressure: Some(512),
                tilt_x: Some(-100),
                tilt_y: Some(50),
                rotation: Some(90),
            })
            .await
            .expect("send pen down");
        wait_for_server_rdpei(&state, |s| s.pen.lock().unwrap().len() == 1).await;
        {
            let pdus = state.pen.lock().unwrap();
            let contact = &pdus[0].frames[0].contacts[0];
            assert_eq!(contact.device_id, 0);
            assert_eq!((contact.x, contact.y), (10, 20));
            assert_eq!(
                contact.contact_flags,
                PenContactFlags::DOWN | PenContactFlags::INRANGE | PenContactFlags::INCONTACT
            );
            assert_eq!(contact.fields.pen_flags, None);
            assert_eq!(contact.fields.pressure, Some(512));
            assert_eq!(contact.fields.tilt_x, Some(-100));
            assert_eq!(contact.fields.tilt_y, Some(50));
            assert_eq!(contact.fields.rotation, Some(90));
        }

        // Move 未提供压力时沿用上一帧压力。
        session
            .send_pen_event(&RdpPenEvent {
                phase: RdpContactPhase::Move,
                x: 30,
                y: 40,
                pressure: None,
                tilt_x: None,
                tilt_y: None,
                rotation: None,
            })
            .await
            .expect("send pen move");
        wait_for_server_rdpei(&state, |s| s.pen.lock().unwrap().len() == 2).await;
        {
            let pdus = state.pen.lock().unwrap();
            let contact = &pdus[1].frames[0].contacts[0];
            assert_eq!((contact.x, contact.y), (30, 40));
            assert_eq!(
                contact.contact_flags,
                PenContactFlags::UPDATE | PenContactFlags::INRANGE | PenContactFlags::INCONTACT
            );
            assert_eq!(contact.fields.pressure, Some(512));
        }

        // Up 保留最后位置并以 UP|INRANGE 结束接触，进入 Hovering 状态。
        session
            .send_pen_event(&RdpPenEvent {
                phase: RdpContactPhase::Up,
                x: 999,
                y: 999,
                pressure: Some(0),
                tilt_x: None,
                tilt_y: None,
                rotation: None,
            })
            .await
            .expect("send pen up");
        wait_for_server_rdpei(&state, |s| s.pen.lock().unwrap().len() == 3).await;
        {
            let pdus = state.pen.lock().unwrap();
            let contact = &pdus[2].frames[0].contacts[0];
            assert_eq!((contact.x, contact.y), (30, 40));
            assert_eq!(
                contact.contact_flags,
                PenContactFlags::UP | PenContactFlags::INRANGE
            );
        }

        // release_all_input 取消仍处于 Hovering 的笔接触。
        session
            .release_all_input()
            .await
            .expect("release pen contact");
        wait_for_server_rdpei(&state, |s| s.pen.lock().unwrap().len() == 4).await;
        {
            let pdus = state.pen.lock().unwrap();
            let contact = &pdus[3].frames[0].contacts[0];
            assert_eq!((contact.x, contact.y), (30, 40));
            assert_eq!(
                contact.contact_flags,
                PenContactFlags::UPDATE | PenContactFlags::CANCELED
            );
        }
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn rdpei_reports_unavailable_when_disabled() {
    run_local(async {
        let server = spawn_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        cfg.enable_rdpei = false;
        let mut session = RdpSession::new(cfg);
        session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("connect without RDPEI");
        let state = session.rdpei_state();
        assert!(!state.available);
        assert!(!state.ready);
        let err = session
            .send_touch_event(&[RdpTouchEvent {
                id: 1,
                phase: RdpContactPhase::Down,
                x: 10,
                y: 10,
            }])
            .await
            .expect_err("touch input should fail without RDPEI channel");
        assert!(
            matches!(err, CoreError::Protocol(_)),
            "unexpected error: {err:?}"
        );
        assert!(!session.rdpei_state().available);
        server.stop();
    })
    .await;
}

#[tokio::test]
async fn connect_progress_reports_login_session_resizable_and_closed_end_reason() {
    run_local(async {
        let (server, updates_tx, _input_rx) = spawn_active_rdp_server(false).await;
        let mut cfg = default_config(server.addr);
        cfg.enable_nla = false;
        let progress = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&progress);
        let mut session = RdpSession::new(cfg)
            .with_progress_callback(move |stage| sink.lock().unwrap().push(stage));
        session
            .connect_with_timeout(PASSWORD, Duration::from_secs(15))
            .await
            .expect("connect with progress callback");
        {
            let recorded = progress.lock().unwrap().clone();
            assert_eq!(
                recorded.first(),
                Some(&RdpConnectProgress::Login { nla: false }),
                "recorded progress: {recorded:?}"
            );
            assert!(recorded.contains(&RdpConnectProgress::Session));
            assert_eq!(
                session.current_progress(),
                Some(RdpConnectProgress::Session)
            );
        }
        assert_eq!(session.last_end_reason(), None);

        let pixels: Vec<u8> = vec![1, 2, 3, 255];
        updates_tx
            .send(DisplayUpdate::Bitmap(BitmapUpdate {
                x: 0,
                y: 0,
                width: NonZeroU16::new(1).unwrap(),
                height: NonZeroU16::new(1).unwrap(),
                format: PixelFormat::RgbA32,
                data: pixels.into(),
                stride: NonZeroUsize::new(4).unwrap(),
            }))
            .expect("server update channel should be open");
        let _ = wait_for_graphics_update(&mut session).await;
        wait_for_display_control_ready(&mut session).await;
        {
            let recorded = progress.lock().unwrap().clone();
            assert!(
                recorded.contains(&RdpConnectProgress::Resizable),
                "Display Control 就绪后应上报 Resizable: {recorded:?}"
            );
            let login = recorded
                .iter()
                .position(|p| matches!(p, RdpConnectProgress::Login { .. }))
                .unwrap();
            let session_pos = recorded
                .iter()
                .position(|p| *p == RdpConnectProgress::Session)
                .unwrap();
            assert!(login < session_pos, "recorded progress: {recorded:?}");
            assert_eq!(
                session.current_progress(),
                Some(RdpConnectProgress::Resizable)
            );
        }

        server.stop();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut terminated = None;
        while terminated.is_none() {
            match tokio::time::timeout_at(deadline, session.next_events()).await {
                Ok(Ok(events)) => {
                    for event in events {
                        if let RdpSessionEvent::Terminate(reason) = event {
                            terminated = Some(reason);
                        }
                    }
                }
                Ok(Err(err)) => panic!("unexpected next_events error after server stop: {err}"),
                Err(_) => panic!("timed out waiting for RDP session termination"),
            }
        }
        assert!(
            terminated.unwrap().contains("closed"),
            "unexpected terminate message"
        );
        assert_eq!(session.last_end_reason(), Some(&RdpEndReason::Closed));
        assert!(!session.is_connected());
    })
    .await;
}

async fn respond_to_x224_with_failure(code: u32) -> SocketAddr {
    use pr_rdp::ironrdp::core::encode_vec;
    use pr_rdp::ironrdp::pdu::nego::{ConnectionConfirm, FailureCode};
    use pr_rdp::ironrdp::pdu::x224::X224;
    use tokio::io::AsyncReadExt as _;
    use tokio::io::AsyncWriteExt as _;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::task::spawn_local(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut request = [0u8; 64];
            let _ = stream.read(&mut request).await;
            let response = encode_vec(&X224(ConnectionConfirm::Failure {
                code: FailureCode::from(code),
            }))
            .unwrap();
            let _ = stream.write_all(&response).await;
            let _ = stream.shutdown().await;
        }
    });
    addr
}

#[tokio::test]
async fn negotiation_failures_map_to_structured_end_reasons() {
    run_local(async {
        let addr = respond_to_x224_with_failure(5).await;
        let mut cfg = default_config(addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);
        let err = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(5))
            .await
            .expect_err("HYBRID_REQUIRED_BY_SERVER must fail negotiation");
        assert!(
            matches!(err, CoreError::Auth(_)),
            "unexpected error: {err:?}"
        );
        assert_eq!(session.last_end_reason(), Some(&RdpEndReason::NlaRequired));

        let addr = respond_to_x224_with_failure(2).await;
        let mut cfg = default_config(addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);
        let err = session
            .connect_with_timeout(PASSWORD, Duration::from_secs(5))
            .await
            .expect_err("SSL_NOT_ALLOWED_BY_SERVER must fail negotiation");
        assert!(
            matches!(err, CoreError::Auth(_)),
            "unexpected error: {err:?}"
        );
        assert_eq!(
            session.last_end_reason(),
            Some(&RdpEndReason::TlsIncompatible)
        );
    })
    .await;
}

#[tokio::test]
async fn connect_timeout_sets_timeout_end_reason() {
    run_local(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hold = tokio::task::spawn_local(async move {
            let (_stream, _) = listener.accept().await.unwrap();
            std::future::pending::<()>().await;
        });
        let mut cfg = default_config(addr);
        cfg.enable_nla = false;
        let mut session = RdpSession::new(cfg);
        let err = session
            .connect_with_timeout(PASSWORD, Duration::from_millis(150))
            .await
            .expect_err("silent server must time out");
        assert!(
            matches!(err, CoreError::Protocol(_)),
            "unexpected error: {err:?}"
        );
        assert_eq!(session.last_end_reason(), Some(&RdpEndReason::Timeout));
        hold.abort();
    })
    .await;
}
