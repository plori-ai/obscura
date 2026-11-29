//! NUT writer for one raw video stream, per https://ffmpeg.org/~michael/nut.txt and FFmpeg's demuxer.

use std::io::{self, IoSlice, Write};

const FILE_ID: &[u8] = b"nut/multimedia container\0";
const MAIN_STARTCODE: u64 = 0x7A56_1F5F_04AD + ((((b'N' as u64) << 8) + b'M' as u64) << 48);
const STREAM_STARTCODE: u64 = 0x1140_5BF2_F9DB + ((((b'N' as u64) << 8) + b'S' as u64) << 48);
const SYNCPOINT_STARTCODE: u64 = 0xE4AD_EECA_4569 + ((((b'N' as u64) << 8) + b'K' as u64) << 48);
const FLAG_KEY: u64 = 1;
const FLAG_CODED_PTS: u64 = 8;
const FLAG_SIZE_MSB: u64 = 32;
const FLAG_CHECKSUM: u64 = 64;
const FLAG_INVALID: u64 = 8192;
const FRAME_CODE: u8 = 1;
const MSB_PTS_SHIFT: u64 = 7;

/// NUT checksum: CRC-32, polynomial 0x04C11DB7, initial value 0, MSB first, no final inversion.
fn crc(mut state: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        state ^= u32::from(byte) << 24;
        for _ in 0..8 {
            state = if state & 0x8000_0000 != 0 { (state << 1) ^ 0x04C1_1DB7 } else { state << 1 };
        }
    }
    state
}

fn put_v(out: &mut Vec<u8>, value: u64) {
    let groups = (64 - value.leading_zeros()).div_ceil(7).max(1);
    for i in (1..groups).rev() {
        out.push(0x80 | (value >> (7 * i)) as u8);
    }
    out.push((value & 0x7f) as u8);
}

fn put_s(out: &mut Vec<u8>, value: i64) {
    put_v(out, 2 * value.unsigned_abs() - u64::from(value > 0));
}

fn packet(startcode: u64, body: &[u8]) -> Vec<u8> {
    let mut out = startcode.to_be_bytes().to_vec();
    let forward = body.len() as u64 + 4;
    put_v(&mut out, forward);
    if forward > 4096 {
        let checksum = crc(0, &out);
        out.extend_from_slice(&checksum.to_be_bytes());
    }
    out.extend_from_slice(body);
    out.extend_from_slice(&crc(0, body).to_be_bytes());
    out
}

pub struct NutWriter<W: Write> {
    out: W,
    frame_bytes: usize,
}

impl<W: Write> NutWriter<W> {
    /// Headers for planar 8-bit 4:2:0 frames; `time_base` is one time unit in seconds, reduced.
    pub fn new(mut out: W, width: u32, height: u32, time_base: (u32, u32), frame_bytes: usize) -> io::Result<Self> {
        let mut main = Vec::new();
        put_v(&mut main, 3);
        put_v(&mut main, 1);
        put_v(&mut main, 65536);
        put_v(&mut main, 1);
        put_v(&mut main, u64::from(time_base.0));
        put_v(&mut main, u64::from(time_base.1));
        let codes = [
            (FLAG_INVALID, 1),
            (FLAG_KEY | FLAG_CODED_PTS | FLAG_SIZE_MSB | FLAG_CHECKSUM, 1),
            (FLAG_INVALID, 253),
        ];
        for (flags, count) in codes {
            put_v(&mut main, flags);
            put_v(&mut main, 6);
            put_s(&mut main, 0);
            put_v(&mut main, 1);
            put_v(&mut main, 0);
            put_v(&mut main, 0);
            put_v(&mut main, 0);
            put_v(&mut main, count);
        }
        put_v(&mut main, 0);
        let mut stream = Vec::new();
        put_v(&mut stream, 0);
        put_v(&mut stream, 0);
        put_v(&mut stream, 4);
        stream.extend_from_slice(b"I420");
        put_v(&mut stream, 0);
        put_v(&mut stream, MSB_PTS_SHIFT);
        put_v(&mut stream, 1 << MSB_PTS_SHIFT);
        put_v(&mut stream, 0);
        put_v(&mut stream, 0);
        put_v(&mut stream, 0);
        put_v(&mut stream, u64::from(width));
        put_v(&mut stream, u64::from(height));
        put_v(&mut stream, 0);
        put_v(&mut stream, 0);
        put_v(&mut stream, 0);
        out.write_all(FILE_ID)?;
        out.write_all(&packet(MAIN_STARTCODE, &main))?;
        out.write_all(&packet(STREAM_STARTCODE, &stream))?;
        Ok(Self { out, frame_bytes })
    }

    /// One frame at `pts` time units, behind its own syncpoint.
    pub fn frame(&mut self, pts: u64, planes: &[&[u8]]) -> io::Result<()> {
        let size: usize = planes.iter().map(|plane| plane.len()).sum();
        if size != self.frame_bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "raw frame size differs from the stream"));
        }
        let mut sync = Vec::new();
        put_v(&mut sync, pts);
        put_v(&mut sync, 0);
        let mut header = packet(SYNCPOINT_STARTCODE, &sync);
        let start = header.len();
        header.push(FRAME_CODE);
        put_v(&mut header, pts + (1 << MSB_PTS_SHIFT));
        put_v(&mut header, size as u64);
        let checksum = crc(0, &header[start..]);
        header.extend_from_slice(&checksum.to_be_bytes());
        let mut slices: Vec<IoSlice<'_>> = std::iter::once(IoSlice::new(&header))
            .chain(planes.iter().map(|plane| IoSlice::new(plane)))
            .collect();
        let mut pending = &mut slices[..];
        while !pending.is_empty() {
            match self.out.write_vectored(pending) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => IoSlice::advance_slices(&mut pending, n),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// The fraction `av_parse_video_rate` derives from `fps.to_string()` (`av_d2q`, bound 1001000).
pub fn frame_rate_ratio(fps: f64) -> Option<(u32, u32)> {
    if !fps.is_normal() || fps <= 0.0 || fps > f64::from(i32::MAX) {
        return None;
    }
    let exponent = (((fps.to_bits() >> 52) & 0x7ff) as i64 - 1022 - 1).max(0);
    let den = 1i128 << (62 - exponent);
    let num = (fps * den as f64 + 0.5).floor() as i128;
    let (num, den) = reduce(num, den, 1_001_000);
    Some((u32::try_from(num).ok().filter(|n| *n > 0)?, u32::try_from(den).ok().filter(|d| *d > 0)?))
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `av_reduce` for positive terms.
fn reduce(mut num: i128, mut den: i128, max: i128) -> (i128, i128) {
    let (mut a0, mut a1) = ((0, 1), (1, 0));
    let g = gcd(num, den);
    if g != 0 {
        num /= g;
        den /= g;
    }
    if num <= max && den <= max {
        a1 = (num, den);
        den = 0;
    }
    while den != 0 {
        let mut x = num / den;
        let next = num - den * x;
        let a2 = (x * a1.0 + a0.0, x * a1.1 + a0.1);
        if a2.0 > max || a2.1 > max {
            if a1.0 != 0 {
                x = (max - a0.0) / a1.0;
            }
            if a1.1 != 0 {
                x = x.min((max - a0.1) / a1.1);
            }
            if den * (2 * x * a1.1 + a0.1) > num * a1.1 {
                a1 = (x * a1.0 + a0.0, x * a1.1 + a0.1);
            }
            break;
        }
        a0 = a1;
        a1 = a2;
        num = den;
        den = next;
    }
    a1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get_v(bytes: &[u8], at: &mut usize) -> u64 {
        let mut value = 0;
        loop {
            let byte = bytes[*at];
            *at += 1;
            value = (value << 7) | u64::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                return value;
            }
        }
    }

    fn take_packet<'a>(bytes: &'a [u8], at: &mut usize, startcode: u64) -> &'a [u8] {
        let start = *at;
        assert_eq!(bytes[*at..*at + 8], startcode.to_be_bytes());
        *at += 8;
        let forward = get_v(bytes, at) as usize;
        if forward > 4096 {
            assert_eq!(crc(0, &bytes[start..*at + 4]), 0);
            *at += 4;
        }
        let packet = &bytes[*at..*at + forward];
        assert_eq!(crc(0, packet), 0, "packet checksum");
        *at += forward;
        &packet[..forward - 4]
    }

    /// Parse the stream back to (pts, payload) pairs, checking every checksum.
    fn frames(bytes: &[u8], frame_bytes: usize) -> Vec<(u64, Vec<u8>)> {
        assert!(bytes.starts_with(FILE_ID));
        let mut at = FILE_ID.len();
        take_packet(bytes, &mut at, MAIN_STARTCODE);
        take_packet(bytes, &mut at, STREAM_STARTCODE);
        let mut out = Vec::new();
        while at < bytes.len() {
            let sync = take_packet(bytes, &mut at, SYNCPOINT_STARTCODE);
            let mut s = 0;
            let global = get_v(sync, &mut s);
            let start = at;
            assert_eq!(bytes[at], FRAME_CODE);
            at += 1;
            let pts = get_v(bytes, &mut at) - (1 << MSB_PTS_SHIFT);
            assert_eq!(pts, global);
            let size = get_v(bytes, &mut at) as usize;
            assert_eq!(size, frame_bytes);
            at += 4;
            assert_eq!(crc(0, &bytes[start..at]), 0, "frame header checksum");
            out.push((pts, bytes[at..at + size].to_vec()));
            at += size;
        }
        out
    }

    #[test]
    fn checksums_match_the_nut_reference_values() {
        assert_eq!(crc(0, &[]), 0);
        assert_eq!(crc(0, &[0, 0]), 0);
        assert_eq!(crc(0, b"123456789"), 0x89A1_897F);
    }

    #[test]
    fn written_frames_read_back_with_their_times_and_bytes() {
        for (width, height, chroma) in [(4u32, 2u32, 2usize), (3, 5, 6), (2000, 1000, 500_000)] {
            let luma = (width * height) as usize;
            let frame_bytes = luma + 2 * chroma;
            let mut out = Vec::new();
            let mut writer = NutWriter::new(&mut out, width, height, (1, 30), frame_bytes).unwrap();
            let mut expected = Vec::new();
            for (n, pts) in [0u64, 1, 5, 127, 128, 129, 100_000].into_iter().enumerate() {
                let y = vec![n as u8; luma];
                let u = vec![(n + 1) as u8; chroma];
                let v = vec![(n + 2) as u8; chroma];
                writer.frame(pts, &[&y, &u, &v]).unwrap();
                expected.push((pts, [y, u, v].concat()));
            }
            assert!(writer.frame(1, &[&[0]]).is_err());
            assert_eq!(frames(&out, frame_bytes), expected);
        }
    }

    #[test]
    fn frame_rates_reduce_as_ffmpeg_parses_them() {
        for (fps, ratio) in [(30.0, (30, 1)), (24.0, (24, 1)), (29.97, (2997, 100)), (23.976, (2997, 125)),
            (59.94, (2997, 50)), (1.0 / 3.0, (1, 3)), (12.5, (25, 2)), (1000.0, (1000, 1))] {
            assert_eq!(frame_rate_ratio(fps), Some(ratio), "{fps}");
        }
        assert_eq!(frame_rate_ratio(0.0), None);
        assert_eq!(frame_rate_ratio(f64::NAN), None);
    }
}
