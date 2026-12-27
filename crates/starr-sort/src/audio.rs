//! A checksum of everything in a file that is not tags. Writing tags moves
//! the audio inside the file; this tells that it is still all there and that
//! the file still finds it.

use std::fs::File;
use std::io::{self, BufReader, ErrorKind, Read, Seek, SeekFrom};

use sha2::{Digest, Sha256};

use crate::tags::Format;
use crate::whole::id3_end;

pub type Sum = [u8; 32];

pub fn sum(file: &mut File, format: Format) -> io::Result<Sum> {
    let mut hash = Sha256::new();
    match format {
        Format::Flac => flac(file, &mut hash)?,
        Format::Mp3 => {
            let start = id3_end(file)?;
            let end = before_tags(file, start)?;
            range(file, start, end, &mut hash)?;
        }
        Format::M4a => mp4(file, &mut hash)?,
        Format::Vorbis => ogg(file, 3, &mut hash)?,
        Format::Opus => ogg(file, 2, &mut hash)?,
    }
    Ok(hash.finalize().into())
}

fn range(file: &mut File, from: u64, to: u64, hash: &mut Sha256) -> io::Result<()> {
    file.seek(SeekFrom::Start(from))?;
    let mut left = to.saturating_sub(from);
    let mut chunk = vec![0; 64 * 1024];
    while left > 0 {
        let most = usize::try_from(left).map_or(chunk.len(), |left| left.min(chunk.len()));
        file.read_exact(&mut chunk[..most])?;
        hash.update(&chunk[..most]);
        left -= most as u64;
    }
    Ok(())
}

fn exact<const N: usize>(file: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Where the `ID3v1` and APE tags at the end of a file begin.
fn before_tags(file: &mut File, start: u64) -> io::Result<u64> {
    let mut end = file.seek(SeekFrom::End(0))?;
    loop {
        if end >= start + 128 {
            file.seek(SeekFrom::Start(end - 128))?;
            if &exact::<3>(file)? == b"TAG" {
                end -= 128;
                continue;
            }
        }
        if end >= start + 32 {
            file.seek(SeekFrom::Start(end - 32))?;
            let foot: [u8; 32] = exact(file)?;
            let number =
                |at| u32::from_le_bytes([foot[at], foot[at + 1], foot[at + 2], foot[at + 3]]);
            let header = if number(20) >> 31 == 1 { 32 } else { 0 };
            let size = u64::from(number(12)) + header;
            if &foot[..8] == b"APETAGEX" && size >= 32 && end >= start + size {
                end -= size;
                continue;
            }
        }
        return Ok(end);
    }
}

/// The description of the stream and all frames.
fn flac(file: &mut File, hash: &mut Sha256) -> io::Result<()> {
    let mut at = id3_end(file)? + 4; // `fLaC`
    loop {
        file.seek(SeekFrom::Start(at))?;
        let head: [u8; 4] = exact(file)?;
        let size = u64::from(u32::from_be_bytes([0, head[1], head[2], head[3]]));
        // The first bit marks the last block, the others the kind.
        if head[0].trailing_zeros() >= 7 {
            range(file, at + 4, at + 4 + size, hash)?;
        }
        at += 4 + size;
        if head[0] & 0x80 != 0 {
            break;
        }
    }
    let end = before_tags(file, at)?;
    range(file, at, end, hash)
}

struct Part {
    kind: [u8; 4],
    from: u64,
    to: u64,
}

/// The boxes of an MP4 file between two places. What is no box any more
/// comes last, as one of kind `rest`.
fn parts(file: &mut File, mut at: u64, end: u64) -> io::Result<Vec<Part>> {
    let mut parts = Vec::new();
    while at < end {
        file.seek(SeekFrom::Start(at))?;
        let mut from = at + 8;
        let mut kind = *b"rest";
        let mut to = end;
        if from <= end {
            let head: [u8; 8] = exact(file)?;
            let size = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
                0 => end - at,
                1 if at + 16 <= end => {
                    from += 8;
                    u64::from_be_bytes(exact(file)?)
                }
                size => size.into(),
            };
            if let Some(stop) = at
                .checked_add(size)
                .filter(|&stop| from <= stop && stop <= end)
            {
                (kind, to) = ([head[4], head[5], head[6], head[7]], stop);
            }
        }
        if &kind == b"rest" {
            from = at;
        }
        parts.push(Part { kind, from, to });
        at = to;
    }
    Ok(parts)
}

/// The media data, and how the tracks find it.
fn mp4(file: &mut File, hash: &mut Sha256) -> io::Result<()> {
    let end = file.seek(SeekFrom::End(0))?;
    let top = parts(file, 0, end)?;
    let media: Vec<&Part> = top.iter().filter(|part| &part.kind == b"mdat").collect();
    for part in &top {
        if matches!(&part.kind, b"mdat" | b"moof" | b"rest") {
            range(file, part.from, part.to, hash)?;
        }
    }
    for part in top.iter().filter(|part| &part.kind == b"moov") {
        mp4_tracks(file, part, &media, hash)?;
    }
    Ok(())
}

fn mp4_tracks(file: &mut File, above: &Part, media: &[&Part], hash: &mut Sha256) -> io::Result<()> {
    for part in parts(file, above.from, above.to)? {
        let width = match &part.kind {
            // The tags are in here, and room for them.
            b"udta" | b"meta" | b"free" | b"skip" => continue,
            b"trak" | b"mdia" | b"minf" | b"stbl" => {
                mp4_tracks(file, &part, media, hash)?;
                continue;
            }
            b"stco" => 4,
            b"co64" => 8,
            _ => {
                hash.update(part.kind);
                range(file, part.from, part.to, hash)?;
                continue;
            }
        };
        // Places in the file: they move with the media data.
        file.seek(SeekFrom::Start(part.from + 8))?;
        let mut table = BufReader::new(file.take((part.to - part.from).saturating_sub(8)));
        let mut entry = vec![0; width];
        while table.read_exact(&mut entry).is_ok() {
            let place = entry
                .iter()
                .fold(0, |all, &byte| (all << 8) | u64::from(byte));
            let inside = (0_u64..)
                .zip(media)
                .find(|(_, media)| (media.from..media.to).contains(&place));
            let (which, place) = inside.map_or((u64::MAX, 0), |(n, media)| (n, place - media.from));
            hash.update(which.to_be_bytes());
            hash.update(place.to_be_bytes());
        }
    }
    Ok(())
}

/// All packets but the second, which holds the tags, and what the pages of
/// audio say about them. The first `heads` packets describe the stream.
fn ogg(file: &mut File, heads: u32, hash: &mut Sha256) -> io::Result<()> {
    file.rewind()?;
    let mut file = BufReader::new(file);
    let mut packet = 0;
    let mut length = 0_u64;
    loop {
        let mut head = [0; 27];
        match file.read_exact(&mut head) {
            Err(err) if err.kind() == ErrorKind::UnexpectedEof => return Ok(()),
            result => result?,
        }
        if &head[..4] != b"OggS" {
            // Something else behind the audio, which `lofty` would drop.
            return Err(ErrorKind::InvalidData.into());
        }
        let mut sizes = vec![0; head[26].into()];
        file.read_exact(&mut sizes)?;
        let mut body = vec![0; sizes.iter().map(|&size| usize::from(size)).sum()];
        file.read_exact(&mut body)?;

        if packet >= heads {
            // Position in time. The checksum counts too: players skip a page
            // whose checksum is wrong.
            hash.update(&head[6..14]);
            let said = u32::from_le_bytes([head[22], head[23], head[24], head[25]]);
            head[22..26].fill(0);
            let real = [&head[..], &sizes, &body]
                .iter()
                .fold(0, |sum, bytes| page_sum(sum, bytes));
            hash.update([u8::from(said == real)]);
        }
        let mut rest = &body[..];
        for size in sizes {
            let (part, after) = rest.split_at(size.into());
            rest = after;
            length += u64::from(size);
            if packet != 1 {
                hash.update(part);
            }
            if size < 255 {
                if packet != 1 {
                    hash.update(length.to_be_bytes());
                }
                packet = packet.saturating_add(1);
                length = 0;
            }
        }
    }
}

/// The checksum of Ogg pages.
fn page_sum(sum: u32, bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        let mut next = 0_u32;
        while at < 256 {
            let mut sum = next << 24;
            next += 1;
            let mut bit = 0;
            while bit < 8 {
                sum = (sum << 1) ^ if sum >> 31 == 1 { 0x04c1_1db7 } else { 0 };
                bit += 1;
            }
            table[at] = sum;
            at += 1;
        }
        table
    };
    bytes.iter().fold(sum, |sum, &byte| {
        (sum << 8) ^ TABLE[usize::from((sum >> 24) as u8 ^ byte)]
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::testing::{TempDir, fixture};

    const TONES: &[(&str, Format)] = &[
        ("tone.flac", Format::Flac),
        ("tone.mp3", Format::Mp3),
        ("tone.m4a", Format::M4a),
        ("tone-index-first.m4a", Format::M4a),
        ("tone.ogg", Format::Vorbis),
        ("tone.opus", Format::Opus),
    ];

    fn sum_of(dir: &TempDir, bytes: &[u8], format: Format) -> io::Result<Sum> {
        let path = dir.path().join("file");
        fs::write(&path, bytes).unwrap();
        sum(&mut File::open(path).unwrap(), format)
    }

    fn find(bytes: &[u8], text: &[u8]) -> usize {
        bytes.windows(text.len()).position(|w| w == text).unwrap()
    }

    #[test]
    fn one_changed_byte_of_audio_is_seen() {
        let dir = TempDir::new();
        for &(name, format) in TONES {
            let whole = fixture(name);
            let right = sum_of(&dir, &whole, format).unwrap();
            let last = match name {
                "tone.m4a" => find(&whole, b"mdat") + 40,
                _ => whole.len() - 10,
            };
            let mut wrong = whole.clone();
            wrong[last] ^= 1;
            assert_ne!(sum_of(&dir, &wrong, format).ok(), Some(right), "{name}");
            let cut = &whole[..last];
            assert_ne!(sum_of(&dir, cut, format).ok(), Some(right), "{name}");
        }
    }

    /// The data is whole, but players look for it at another place.
    #[test]
    fn a_wrong_place_in_an_m4a_is_seen() {
        let dir = TempDir::new();
        for name in ["tone.m4a", "tone-index-first.m4a"] {
            let mut bytes = fixture(name);
            let right = sum_of(&dir, &bytes, Format::M4a).unwrap();
            let at = find(&bytes, b"stco") + 4 + 8 + 3;
            bytes[at] ^= 1;
            assert_ne!(sum_of(&dir, &bytes, Format::M4a).unwrap(), right);
        }
    }

    /// Players skip such a page.
    #[test]
    fn a_wrong_checksum_of_an_ogg_page_is_seen() {
        let dir = TempDir::new();
        for (name, format) in [("tone.ogg", Format::Vorbis), ("tone.opus", Format::Opus)] {
            let mut bytes = fixture(name);
            let right = sum_of(&dir, &bytes, format).unwrap();
            let last = bytes.windows(4).rposition(|w| w == b"OggS").unwrap();
            bytes[last + 22] ^= 1;
            assert_ne!(sum_of(&dir, &bytes, format).unwrap(), right, "{name}");
        }
    }

    #[test]
    fn tags_at_the_end_of_an_mp3_do_not_count() {
        let dir = TempDir::new();
        let mut bytes = fixture("tone.mp3");
        let right = sum_of(&dir, &bytes, Format::Mp3).unwrap();
        bytes.extend(b"APETAGEX\xd0\x07\0\0\x20\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
        bytes.extend(b"TAG");
        bytes.resize(bytes.len() + 125, 0);
        assert_eq!(sum_of(&dir, &bytes, Format::Mp3).unwrap(), right);
    }
}
