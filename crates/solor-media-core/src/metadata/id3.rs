use std::{
    io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom},
    sync::LazyLock,
};
use symphonia::{
    core::{
        common::{Limit, Tier},
        errors::Result,
        formats::probe::{Probe, ProbeMetadataData, ProbeableMetadata, Score, Scoreable},
        io::{MediaSource, MediaSourceStream, ReadBytes, ScopedStream, SeekBuffered},
        meta::{MetadataBuffer, MetadataInfo, MetadataOptions, MetadataReader},
    },
    default::meta::Id3v2Reader,
};

/// Container probe that bounds embedded ID3 artwork reads.
pub static PROBE: LazyLock<Probe> = LazyLock::new(|| {
    let mut probe = Probe::default();
    symphonia::default::register_enabled_formats(&mut probe);
    probe.register_metadata_at_tier::<FilteredId3<'_>>(Tier::Preferred);
    probe
});

struct FilteredId3<'a> {
    tag: Id3v2Reader<'static>,
    source: MediaSourceStream<'a>,
}

impl Scoreable for FilteredId3<'_> {
    fn score(source: ScopedStream<&mut MediaSourceStream<'_>>) -> Result<Score> {
        Id3v2Reader::score(source)
    }
}

impl ProbeableMetadata<'_> for FilteredId3<'_> {
    fn probe_data() -> &'static [ProbeMetadataData] {
        Id3v2Reader::probe_data()
    }

    fn try_probe_new(
        mut source: MediaSourceStream<'_>,
        options: MetadataOptions,
    ) -> Result<Box<dyn MetadataReader + '_>> {
        if source.is_seekable()
            && let Limit::Maximum(limit) = options.limit_visual_bytes
        {
            let start = source.pos();
            if let Some(bytes) = filter_pictures(&mut source, limit as u64)? {
                let stream =
                    MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
                return Ok(Box::new(FilteredId3 {
                    tag: Id3v2Reader::try_new(stream, options)?,
                    source,
                }));
            }
            seek(&mut source, start)?;
        }
        Id3v2Reader::try_probe_new(source, options)
    }
}

impl MetadataReader for FilteredId3<'_> {
    fn metadata_info(&self) -> &MetadataInfo {
        self.tag.metadata_info()
    }
    fn read_all(&mut self) -> Result<MetadataBuffer> {
        self.tag.read_all()
    }
    fn into_inner<'a>(self: Box<Self>) -> MediaSourceStream<'a>
    where
        Self: 'a,
    {
        self.source
    }
}

fn seek(source: &mut MediaSourceStream<'_>, pos: u64) -> io::Result<()> {
    if source.seek_buffered(pos) != pos {
        source.seek(SeekFrom::Start(pos))?;
    }
    Ok(())
}

fn syncsafe(bytes: [u8; 4]) -> Option<u32> {
    bytes
        .into_iter()
        .try_fold(0, |n, b| (b < 128).then_some(n << 7 | u32::from(b)))
}

// Keep the original source at the audio offset. Symphonia parses the remaining frames,
// including text encodings and chapters, from a tag containing just the retained ranges.
fn filter_pictures(source: &mut MediaSourceStream<'_>, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0; 10];
    source.read_exact(&mut header)?;
    let version = header[3];
    let Some(size) = syncsafe(header[6..].try_into().unwrap()) else {
        return Ok(None);
    };
    if !matches!(version, 2..=4) || header[4] == 255 || u64::from(size) <= limit {
        return Ok(None);
    }
    // Older tags can apply unsynchronisation to the whole body. Their frame
    // lengths then describe decoded bytes and cannot be used as file offsets.
    let flags = header[5];
    let allowed_flags = match version {
        2 => 0,
        3 => 0x60,
        _ => 0x70,
    };
    if flags & !allowed_flags != 0 {
        return Ok(None);
    }
    let end = source.pos() + u64::from(size);
    if source.byte_len().is_none_or(|len| end > len) {
        return Ok(None);
    }
    if flags & 0x40 != 0 {
        if size < 4 {
            return Ok(None);
        }
        let mut bytes = [0; 4];
        source.read_exact(&mut bytes)?;
        let extra = if version == 3 {
            u32::from_be_bytes(bytes)
        } else {
            let Some(extra) = syncsafe(bytes).and_then(|n| n.checked_sub(4)) else {
                return Ok(None);
            };
            extra
        };
        let next = source.pos() + u64::from(extra);
        if next > end {
            return Ok(None);
        }
        seek(source, next)?;
    }
    let mut kept = Vec::new();
    let frames_start = source.pos();
    let mut start = frames_start;
    let mut pos = start;
    let frame_header = if version == 2 { 6 } else { 10 };
    while end - pos >= frame_header {
        let mut frame = [0; 10];
        source.read_exact(&mut frame[..frame_header as usize])?;
        if frame[0] == 0 {
            break;
        }
        let (picture, length) = match version {
            2 => (
                &frame[..3] == b"PIC",
                u32::from_be_bytes([0, frame[3], frame[4], frame[5]]),
            ),
            3 => (
                &frame[..4] == b"APIC",
                u32::from_be_bytes(frame[4..8].try_into().unwrap()),
            ),
            _ => {
                let Some(len) = syncsafe(frame[4..8].try_into().unwrap()) else {
                    return Ok(None);
                };
                (&frame[..4] == b"APIC", len)
            }
        };
        let length = u64::from(length);
        let next = source.pos() + length;
        if next > end {
            return Ok(None);
        }
        if picture
            && length > limit
            && frame[9] == 0
            && match exceeds_picture_budget(source, length, version, limit) {
                Ok(exceeds) => exceeds,
                // A truncated picture description belongs to this frame only.
                Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => true,
                Err(err) => return Err(err),
            }
        {
            if start < pos {
                kept.push(start..pos);
            }
            start = next;
        }
        seek(source, next)?;
        pos = next;
    }
    if start == frames_start {
        return Ok(None);
    }
    kept.push(start..pos);
    header[5] = 0;
    let length: u64 = kept.iter().map(|r| r.end - r.start).sum();
    for (byte, shift) in header[6..].iter_mut().zip([21, 14, 7, 0]) {
        *byte = ((length >> shift) & 127) as u8;
    }
    let mut tag = Vec::with_capacity(header.len() + length as usize);
    tag.extend_from_slice(&header);
    for range in kept {
        seek(source, range.start)?;
        let len = (range.end - range.start) as usize;
        let from = tag.len();
        tag.resize(from + len, 0);
        source.read_exact(&mut tag[from..])?;
    }
    seek(source, end)?;
    Ok(Some(tag))
}

fn exceeds_picture_budget(
    source: &mut MediaSourceStream<'_>,
    length: u64,
    version: u8,
    limit: u64,
) -> io::Result<bool> {
    if limit == 0 {
        return Ok(true);
    }
    let mut input = BufReader::new(source.take(length));
    let mut encoding = [0];
    input.read_exact(&mut encoding)?;
    if version == 2 {
        input.read_exact(&mut [0; 3])?;
    } else {
        input.skip_until(0)?;
    }
    input.read_exact(&mut [0])?; // Picture type.
    if matches!(encoding[0], 1 | 2) {
        let mut unit = [0; 2];
        loop {
            input.read_exact(&mut unit)?;
            if unit == [0, 0] {
                break;
            }
        }
    } else {
        input.skip_until(0)?;
    }
    Ok(input.get_ref().limit() + input.buffer().len() as u64 > limit)
}

#[cfg(test)]
#[path = "../../tests/unit/id3.rs"]
mod tests;
