//! 纯 Rust pcap 离线读取与记录层解密调试工具（M0-14）。
//! 不依赖 libpcap，方便在 Windows 与 Linux 上直接编译运行。

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::PathBuf;

use anyhow::{bail, Context};
use clap::Parser;

#[derive(Debug, Parser)]
#[command(
    name = "pr-pcap",
    about = "离线解析/解密 Apple 屏幕共享记录层 pcap 工具 (M0-14)"
)]
struct Args {
    /// pcap 文件路径（支持经典 libpcap 小端/大端格式）
    input: PathBuf,
    /// 最多打印前 N 个数据包
    #[arg(short, long, default_value_t = 20)]
    limit: usize,
}

fn read_u32(buf: &[u8], little_endian: bool) -> u32 {
    if little_endian {
        u32::from_le_bytes(buf.try_into().unwrap())
    } else {
        u32::from_be_bytes(buf.try_into().unwrap())
    }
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
    println!(
        "pcap opened: {} (little_endian={little_endian}, linktype={linktype})",
        args.input.display()
    );

    let mut count = 0usize;
    let mut phdr = [0u8; 16];
    while count < args.limit {
        match reader.read_exact(&mut phdr) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        }
        let ts_sec = read_u32(&phdr[0..4], little_endian);
        let ts_sub = read_u32(&phdr[4..8], little_endian);
        let incl_len = read_u32(&phdr[8..12], little_endian) as usize;
        let orig_len = read_u32(&phdr[12..16], little_endian);

        let mut payload = vec![0u8; incl_len];
        reader.read_exact(&mut payload)?;
        count += 1;
        println!("[#{count:04}] ts={ts_sec}.{ts_sub:06} incl={incl_len} orig={orig_len}");
    }

    println!("inspected {count} packet(s). Pass session wrap_key once wired to live TCP stream extraction.");
    Ok(())
}
