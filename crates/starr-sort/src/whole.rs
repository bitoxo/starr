//! Is the file complete? A FLAC or MP3 that stopped half way through a
//! download still says its full length at the start. The other formats mostly
//! cannot be read at all then, or are shorter than their track.

use std::io::{self, Read, Seek, SeekFrom};

/// Longer than the last frame of any FLAC.
const FLAC_END: u64 = 2 * 1024 * 1024;

/// Whether the last second of a FLAC is there. `None` if the file does not
/// say how long it is.
pub fn flac_is_whole(file: &mut (impl Read + Seek)) -> io::Result<Option<bool>> {
    let start = id3_end(file)?;
    file.seek(SeekFrom::Start(start))?;
    // `fLaC`, a block header, and the block that describes the stream
    let mut info = [0; 42];
    file.read_exact(&mut info)?;
    let block = u64::from(u16::from_be_bytes([info[10], info[11]]));
    let packed = info[18..26]
        .iter()
        .fold(0, |number, &byte| (number << 8) | u64::from(byte));
    let (rate, total) = (packed >> 44, packed & 0xf_ffff_ffff);
    if total == 0 {
        return Ok(None);
    }
    let size = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(size.saturating_sub(FLAC_END).max(start)))?;
    let mut end = Vec::new();
    file.read_to_end(&mut end)?;
    Ok(Some((0..end.len()).any(|at| {
        frame_start(&end[at..], block)
            .is_some_and(|sample| sample < total && sample + block.max(1) + rate >= total)
    })))
}

/// The number of the first sample of the frame that starts here, if one
/// does: its header has a checksum.
fn frame_start(bytes: &[u8], block: u64) -> Option<u64> {
    let header = bytes.get(..16.min(bytes.len()))?;
    if header.len() < 6 || header[0] != 0xff || header[1] & 0xfe != 0xf8 {
        return None;
    }
    // A number written like a character of UTF-8, up to seven bytes.
    let more = match header[4].leading_ones() {
        0 => 0,
        ones @ 2..=7 => ones as usize - 1,
        _ => return None,
    };
    let first = u64::from(header[4]) & (0x7f_u64 >> if more == 0 { 0 } else { more + 1 });
    let number = header
        .get(5..5 + more)?
        .iter()
        .fold(first, |number, &byte| {
            (number << 6) | u64::from(byte & 0x3f)
        });
    let extra = match header[2] >> 4 {
        6 => 1,
        7 => 2,
        _ => 0,
    } + match header[2] & 0x0f {
        12 => 1,
        13 | 14 => 2,
        _ => 0,
    };
    let length = 5 + more + extra;
    if crc8(header.get(..length)?) != *header.get(length)? {
        return None;
    }
    // Blocks of one size are counted, others say their first sample.
    Some(if header[1] & 1 == 0 {
        number * block
    } else {
        number
    })
}

pub fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |crc, byte| {
        (0..8).fold(crc ^ byte, |crc, _| {
            (crc << 1) ^ if crc & 0x80 == 0 { 0 } else { 0x07 }
        })
    })
}

/// Whether an MP3 has the bytes its first frame announces. `None` if it
/// announces none: its length was then taken from its size.
pub fn mp3_is_whole(file: &mut (impl Read + Seek)) -> io::Result<Option<bool>> {
    let size = file.seek(SeekFrom::End(0))?;
    let start = id3_end(file)?;
    file.seek(SeekFrom::Start(start))?;
    let mut head = Vec::new();
    file.take(4096).read_to_end(&mut head)?;
    let Some(at) = head.windows(4).position(|w| w == b"Xing" || w == b"Info") else {
        return Ok(None);
    };
    let number = |at: usize| {
        let bytes = head.get(at..at + 4)?;
        Some(u64::from(u32::from_be_bytes(bytes.try_into().ok()?)))
    };
    let (Some(flags), 2 | 3) = (number(at + 4), number(at + 4).unwrap_or(0) & 3) else {
        return Ok(None);
    };
    let announced = number(at + 8 + if flags & 1 == 1 { 4 } else { 0 }).unwrap_or(0);
    // Some programs count a little differently.
    let is_there = size.saturating_sub(start) >= announced - announced / 50;
    Ok((announced > 0).then_some(is_there))
}

/// Where the ID3 tags at the start of the file end.
pub fn id3_end(file: &mut (impl Read + Seek)) -> io::Result<u64> {
    let mut end = 0;
    loop {
        file.seek(SeekFrom::Start(end))?;
        let mut head = [0; 10];
        match file.read_exact(&mut head) {
            Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(end),
            result => result?,
        }
        if &head[..3] != b"ID3" {
            return Ok(end);
        }
        let size = head[6..]
            .iter()
            .fold(0, |size, &byte| (size << 7) | u64::from(byte & 0x7f));
        end += 10 + size + if head[5] & 0x10 == 0 { 0 } else { 10 };
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::testing::{fixture, flac};

    #[test]
    fn a_file_that_stops_half_way() {
        for cut in [1, 2, 3, 5] {
            let part = |bytes: Vec<u8>| {
                let length = bytes.len() * cut / 6;
                Cursor::new(bytes[..length].to_vec())
            };
            let whole = mp3_is_whole(&mut part(fixture("tone.mp3"))).unwrap();
            assert_eq!(whole, Some(false), "{cut}");
        }
        // Fixtures of one second end too early to tell; this one is longer.
        let mut long = flac(60_000);
        assert_eq!(flac_is_whole(&mut Cursor::new(&long)).unwrap(), Some(true));
        long.truncate(42);
        assert_eq!(flac_is_whole(&mut Cursor::new(&long)).unwrap(), Some(false));
    }

    #[test]
    fn whole_files_pass() {
        let flac = flac_is_whole(&mut Cursor::new(fixture("tone.flac")));
        assert_eq!(flac.unwrap(), Some(true));
        let mp3 = mp3_is_whole(&mut Cursor::new(fixture("tone.mp3")));
        assert_eq!(mp3.unwrap(), Some(true));
    }
}
