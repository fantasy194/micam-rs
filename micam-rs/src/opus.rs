//! Frame raw MIoT Opus packets for FFmpeg's Ogg demuxer. No audio is written to disk.
use ogg::writing::{PacketWriteEndInfo::EndPage, PacketWriter};
use std::io;

pub struct OpusStream {
    writer: PacketWriter<'static, Vec<u8>>,
    granule: u64,
}

// RFC 6716 sections 3.1 and 3.2. Ogg Opus always counts samples at 48 kHz.
fn samples(packet: &[u8]) -> Option<u64> {
    let toc = *packet.first()?;
    let per_frame = match toc >> 3 {
        0..=11 => [480, 960, 1920, 2880][(toc >> 3 & 3) as usize],
        12..=15 => [480, 960][(toc >> 3 & 1) as usize],
        _ => 120 << (toc >> 3 & 3),
    };
    let count = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u64::from(*packet.get(1)? & 63),
    };
    let n = per_frame * count;
    (1..=5760).contains(&n).then_some(n)
}

impl OpusStream {
    pub fn new() -> io::Result<Self> {
        let mut writer = PacketWriter::new(Vec::new());
        // Mapping family 0, stereo output. Opus decodes mono packets to both channels.
        let mut head = b"OpusHead\x01\x02\0\0".to_vec();
        head.extend(48000u32.to_le_bytes());
        head.extend([0, 0, 0]);
        writer.write_packet(head, 1, EndPage, 0)?;
        writer.write_packet(&b"OpusTags\0\0\0\0\0\0\0\0"[..], 1, EndPage, 0)?;
        Ok(Self { writer, granule: 0 })
    }

    pub fn packet(&mut self, data: Vec<u8>) -> io::Result<Vec<u8>> {
        let Some(duration) = samples(&data) else {
            return Ok(Vec::new());
        };
        self.granule += duration;
        self.writer.write_packet(data, 1, EndPage, self.granule)?;
        Ok(std::mem::take(self.writer.inner_mut()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packet_durations_and_invalid_tocs() {
        assert_eq!(samples(&[0xb9]), Some(1920));
        assert_eq!(samples(&[0xba]), Some(1920));
        assert_eq!(samples(&[0x18]), Some(2880));
        assert_eq!(samples(&[0x83, 4]), Some(480));
        for bad in [&[][..], &[3], &[3, 0], &[0x1b, 3]] {
            assert_eq!(samples(bad), None);
        }
    }

    #[test]
    fn headers_once_and_granules_advance() {
        let mut s = OpusStream::new().unwrap();
        let mut bytes = s.packet(vec![0xf8, 0xff, 0xfe]).unwrap();
        bytes.extend(s.packet(vec![0xf8, 0xff, 0xfe]).unwrap());
        let mut r = ogg::reading::PacketReader::new(io::Cursor::new(bytes));
        assert!(r
            .read_packet_expected()
            .unwrap()
            .data
            .starts_with(b"OpusHead"));
        assert!(r
            .read_packet_expected()
            .unwrap()
            .data
            .starts_with(b"OpusTags"));
        assert_eq!(r.read_packet_expected().unwrap().absgp_page(), 960);
        assert_eq!(r.read_packet_expected().unwrap().absgp_page(), 1920);
    }
}
