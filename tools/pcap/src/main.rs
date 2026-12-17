//! 纯 Rust pcap 离线解析与记录层解密调试工具（M0-14）。
//!
//! 特性：
//! - 支持经典 libpcap（小端/大端），零 C/libpcap 依赖（Windows/Linux 直接可编译）。
//! - 支持解析 Ethernet (linktype 1) + IPv4 + TCP，并按 `--port` 过滤（默认 5900）。
//! - 提供 `--key-hex` / `--iv-hex`（各 32 个十六进制字符 / 16 字节），直接调用
//!   `pr_apple::RecordLayer::open` 解密记录层并识别 `0x44f` / `0x450` / `0x451` / `0x1c` / `0x1d` 等消息头。

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::PathBuf;

use anyhow::{bail, Context};
use clap::Parser;
use pr_apple::{parse_metadata_message, RecordLayer, MSG_REKEY};

#[derive(Debug, Parser)]
#[command(
    name = "pr-pcap",
    about = "离线解析/解密 Apple 屏幕共享记录层 pcap 工具 (M0-14)"
)]
struct Args {
    /// pcap 文件路径（支持经典 libpcap 小端/大端格式）
    input: PathBuf,
    /// 按 TCP 源/目的端口过滤（默认 5900）
    #[arg(short, long, default_value_t = 5900)]
    port: u16,
    /// 最多打印前 N 个匹配的 TCP 载荷包
    #[arg(short, long, default_value_t = 50)]
    limit: usize,
    /// 可选：16 字节 AES-128 记录层密钥（32 位十六进制）
    #[arg(long)]
    key_hex: Option<String>,
    /// 可选：16 字节 AES-128 初始 IV（32 位十六进制）
    #[arg(long)]
    iv_hex: Option<String>,
}

/// 从 Ethernet + IPv4 + TCP 帧中提取 `(src_port, dst_port, tcp_payload)`。
fn parse_eth_ipv4_tcp(frame: &[u8]) -> Option<(u16, u16, &[u8])> {
    if frame.len() < 14 + 20 + 20 {
        return None;
    }
    let ethertype = u16::from_be_bytes([frame[12], frame[13]]);
    if ethertype != 0x0800 {
        return None;
    }
    let ip = &frame[14..];
    if (ip[0] >> 4) != 4 {
        return None;
    }
    let ihl = ((ip[0] & 0x0f) as usize) * 4;
    if ihl < 20 || ip.len() < ihl + 20 {
        return None;
    }
    // IP protocol 6 = TCP
    if ip[9] != 6 {
        return None;
    }
    let total_len = u16::from_be_bytes([ip[2], ip[3]]) as usize;
    let ip_end = total_len.min(ip.len());
    if ip_end < ihl + 20 {
        return None;
    }
    let tcp = &ip[ihl..ip_end];
    let src_port = u16::from_be_bytes([tcp[0], tcp[1]]);
    let dst_port = u16::from_be_bytes([tcp[2], tcp[3]]);
    let data_offset = ((tcp[12] >> 4) as usize) * 4;
    if data_offset < 20 || tcp.len() < data_offset {
        return None;
    }
    Some((src_port, dst_port, &tcp[data_offset..]))
}

fn parse_hex_16(s: &str) -> anyhow::Result<[u8; 16]> {
    let clean = s.trim();
    if clean.len() != 32 {
        bail!("expected 32 hex chars (16 bytes), got {}", clean.len());
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&clean[i * 2..i * 2 + 2], 16)
            .with_context(|| format!("invalid hex byte at offset {}", i * 2))?;
    }
    Ok(out)
}

fn read_u32(buf: &[u8], little_endian: bool) -> u32 {
    if little_endian {
        u32::from_le_bytes(buf.try_into().unwrap())
    } else {
        u32::from_be_bytes(buf.try_into().unwrap())
    }
}

fn describe_plaintext(pt: &[u8]) -> String {
    if pt.len() >= 2 {
        let tag = u16::from_be_bytes([pt[0], pt[1]]);
        if tag == MSG_REKEY {
            return format!("REKEY(0x{tag:04x}) len={}", pt.len());
        }
    }
    if let Ok(evt) = parse_metadata_message(pt) {
        return format!("{evt:?}");
    }
    let preview_len = pt.len().min(16);
    format!("len={} head={:02x?}", pt.len(), &pt[..preview_len])
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let file = File::open(&args.input)
        .with_context(|| format!("failed to open pcap file {}", args.input.display()))?;
    let mut reader = BufReader::new(file);

    let mut ghdr = [0u8; 24];
    reader
        .read_exact(&mut ghdr)
        .context("failed to read 24-byte pcap global header")?;

    let magic = &ghdr[0..4];
    let little_endian = match magic {
        [0xd4, 0xc3, 0xb2, 0xa1] | [0x4d, 0x3c, 0xb2, 0xa1] => true,
        [0xa1, 0xb2, 0xc3, 0xd4] | [0xa1, 0xb2, 0x3c, 0x4d] => false,
        other => bail!("unsupported pcap magic: {other:02x?}"),
    };
    let linktype = read_u32(&ghdr[20..24], little_endian);

    let mut decryptor = match (args.key_hex.as_deref(), args.iv_hex.as_deref()) {
        (Some(k), Some(iv)) => Some(RecordLayer::from_shared_key(
            parse_hex_16(k)?,
            parse_hex_16(iv)?,
        )),
        (None, None) => None,
        _ => bail!("both --key-hex and --iv-hex must be provided together"),
    };

    println!(
        "pcap opened: {} (le={little_endian}, linktype={linktype}, port={}, decrypt={})",
        args.input.display(),
        args.port,
        decryptor.is_some()
    );

    let mut total = 0usize;
    let mut matched = 0usize;
    let mut phdr = [0u8; 16];
    while matched < args.limit {
        match reader.read_exact(&mut phdr) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        }
        let ts_sec = read_u32(&phdr[0..4], little_endian);
        let ts_sub = read_u32(&phdr[4..8], little_endian);
        let incl_len = read_u32(&phdr[8..12], little_endian) as usize;

        let mut frame = vec![0u8; incl_len];
        reader.read_exact(&mut frame)?;
        total += 1;

        if linktype != 1 {
            continue;
        }
        let Some((src_port, dst_port, tcp_payload)) = parse_eth_ipv4_tcp(&frame) else {
            continue;
        };
        if (src_port != args.port && dst_port != args.port) || tcp_payload.is_empty() {
            continue;
        }
        matched += 1;
        let dir = if dst_port == args.port {
            "C->S"
        } else {
            "S->C"
        };

        if let Some(layer) = decryptor.as_mut() {
            match layer.open(tcp_payload) {
                Ok(pt) => println!(
                    "[#{matched:04}] {ts_sec}.{ts_sub:06} {dir} {src_port}->{dst_port} {}",
                    describe_plaintext(&pt)
                ),
                Err(err) => println!(
                    "[#{matched:04}] {ts_sec}.{ts_sub:06} {dir} {src_port}->{dst_port} (raw tcp len={}, decrypt skipped: {err})",
                    tcp_payload.len()
                ),
            }
        } else {
            println!(
                "[#{matched:04}] {ts_sec}.{ts_sub:06} {dir} {src_port}->{dst_port} tcp_len={}",
                tcp_payload.len()
            );
        }
    }

    println!("scanned {total} packet(s), matched {matched} RFB TCP payload packet(s).");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pr_apple::display::META_DISPLAY_LAYOUT;

    fn build_eth_ipv4_tcp(src_port: u16, dst_port: u16, payload: &[u8]) -> Vec<u8> {
        let mut frame = Vec::new();
        // Ethernet header (14 bytes)
        frame.extend_from_slice(&[0u8; 12]);
        frame.extend_from_slice(&0x0800u16.to_be_bytes());
        // IPv4 header (20 bytes)
        let ip_len = (20 + 20 + payload.len()) as u16;
        let mut ip = [0u8; 20];
        ip[0] = 0x45; // v4, IHL=5
        ip[2..4].copy_from_slice(&ip_len.to_be_bytes());
        ip[9] = 6; // TCP
        frame.extend_from_slice(&ip);
        // TCP header (20 bytes)
        let mut tcp = [0u8; 20];
        tcp[0..2].copy_from_slice(&src_port.to_be_bytes());
        tcp[2..4].copy_from_slice(&dst_port.to_be_bytes());
        tcp[12] = 0x50; // data offset = 5 (20 bytes)
        frame.extend_from_slice(&tcp);
        frame.extend_from_slice(payload);
        frame
    }

    #[test]
    fn extract_tcp_and_decrypt_record_metadata() {
        let key = [0x42u8; 16];
        let iv = [0x11u8; 16];
        let mut sender = RecordLayer::from_shared_key(key, iv);
        let mut receiver = RecordLayer::from_shared_key(key, iv);

        let mut meta = Vec::new();
        meta.extend_from_slice(&META_DISPLAY_LAYOUT.to_be_bytes());
        meta.extend_from_slice(&8u32.to_be_bytes());
        meta.extend_from_slice(&1920u32.to_be_bytes());
        meta.extend_from_slice(&1080u32.to_be_bytes());

        let sealed = sender.seal(&meta).unwrap();
        let frame = build_eth_ipv4_tcp(5900, 51234, &sealed);
        let (src, dst, payload) = parse_eth_ipv4_tcp(&frame).unwrap();
        assert_eq!((src, dst), (5900, 51234));

        let pt = receiver.open(payload).unwrap();
        let desc = describe_plaintext(&pt);
        assert!(desc.contains("DisplayLayout"));
        assert!(desc.contains("1920"));
    }

    #[test]
    fn parse_hex_16_validates_length() {
        assert_eq!(
            parse_hex_16("00112233445566778899aabbccddeeff").unwrap()[1],
            0x11
        );
        assert!(parse_hex_16("abcd").is_err());
    }
}
