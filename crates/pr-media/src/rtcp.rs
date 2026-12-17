//! RTCP 反馈报文构造：RR、PLI、FIR（M0-11）。

pub const RTCP_VERSION: u8 = 2;
pub const RTCP_PT_RR: u8 = 201;
pub const RTCP_PT_PSFB: u8 = 206;
pub const PSFB_FMT_PLI: u8 = 1;
pub const PSFB_FMT_FIR: u8 = 4;

/// 构造 RFC 4585 PLI（Picture Loss Indication）关键帧请求。
pub fn build_pli(sender_ssrc: u32, media_ssrc: u32) -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = (RTCP_VERSION << 6) | PSFB_FMT_PLI;
    pkt[1] = RTCP_PT_PSFB;
    // length in 32-bit words minus 1 = 2 (12 bytes total)
    pkt[2..4].copy_from_slice(&2u16.to_be_bytes());
    pkt[4..8].copy_from_slice(&sender_ssrc.to_be_bytes());
    pkt[8..12].copy_from_slice(&media_ssrc.to_be_bytes());
    pkt
}

/// 构造 RFC 5104 FIR（Full Intra Request）关键帧请求。
pub fn build_fir(sender_ssrc: u32, media_ssrc: u32, seq_nr: u8) -> [u8; 20] {
    let mut pkt = [0u8; 20];
    pkt[0] = (RTCP_VERSION << 6) | PSFB_FMT_FIR;
    pkt[1] = RTCP_PT_PSFB;
    // length = 4 (20 bytes total)
    pkt[2..4].copy_from_slice(&4u16.to_be_bytes());
    pkt[4..8].copy_from_slice(&sender_ssrc.to_be_bytes());
    // RFC 5104: media source SSRC MUST be 0 in FIR common header
    pkt[8..12].copy_from_slice(&0u32.to_be_bytes());
    // FCI entry: target SSRC + sequence number + 3 reserved bytes
    pkt[12..16].copy_from_slice(&media_ssrc.to_be_bytes());
    pkt[16] = seq_nr;
    pkt
}

/// 构造空/单源 RTCP Receiver Report（RR），亦用于 NAT/防火墙保活打开 5900/5901 映射。
pub fn build_receiver_report(sender_ssrc: u32) -> [u8; 8] {
    let mut pkt = [0u8; 8];
    pkt[0] = RTCP_VERSION << 6; // RC=0
    pkt[1] = RTCP_PT_RR;
    pkt[2..4].copy_from_slice(&1u16.to_be_bytes()); // 8 bytes total
    pkt[4..8].copy_from_slice(&sender_ssrc.to_be_bytes());
    pkt
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pli_and_fir_headers_match_rfc() {
        let pli = build_pli(0x1111_2222, 0x3333_4444);
        assert_eq!(pli[0], 0x81);
        assert_eq!(pli[1], RTCP_PT_PSFB);
        assert_eq!(
            u32::from_be_bytes(pli[8..12].try_into().unwrap()),
            0x3333_4444
        );

        let fir = build_fir(0x1111_2222, 0x3333_4444, 7);
        assert_eq!(fir[0], 0x84);
        assert_eq!(fir[1], RTCP_PT_PSFB);
        assert_eq!(
            u32::from_be_bytes(fir[12..16].try_into().unwrap()),
            0x3333_4444
        );
        assert_eq!(fir[16], 7);
    }
}
