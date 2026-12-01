use super::selected_tags;
use solor_media_core::TrackMetadata;
use std::io::{Cursor, Read, SeekFrom};
use symphonia::{
    core::{
        formats::TrackType,
        io::{MediaSource, MediaSourceStream},
        meta::{
            MetadataBuilder, MetadataInfo, MetadataLog, MetadataReader,
            well_known::METADATA_ID_WAVE,
        },
    },
    default::meta::{Id3v2Reader, embedded::riff::parse_riff_info_chunk},
};

pub(super) fn read(
    mut source: Box<dyn MediaSource + '_>,
    track_type: TrackType,
) -> Option<TrackMetadata> {
    let mut header = [0; 12];
    source.read_exact(&mut header).ok()?;
    if &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        source.seek(SeekFrom::Start(0)).ok()?;
        return super::probe(source, track_type);
    }
    let length = u32::from_le_bytes(header[4..8].try_into().ok()?);
    let end = if length == u32::MAX {
        source.byte_len()?
    } else {
        u64::from(length) + 8
    };
    if end > source.byte_len()? {
        return None;
    }

    // WavReader 0.6.1 discards the RIFF INFO revisions when it reaches the
    // data chunk. Walk the metadata chunks and reuse Symphonia's tag decoders.
    let mut tags = MetadataLog::default();
    chunks(source.as_mut(), 12, end, |source, kind, start, end| {
        match &kind {
            b"LIST" if end - start >= 4 => {
                let mut form = [0; 4];
                source.read_exact(&mut form).ok()?;
                if &form == b"INFO" {
                    let mut info = MetadataBuilder::new(MetadataInfo {
                        metadata: METADATA_ID_WAVE,
                        short_name: "wave",
                        long_name: "Waveform Audio File Format",
                    });
                    chunks(source, start + 4, end, |source, id, start, end| {
                        if matches!(&id, b"INAM" | b"IART" | b"IPRD" | b"TITL") {
                            let mut bytes = Vec::new();
                            source.take(end - start).read_to_end(&mut bytes).ok()?;
                            parse_riff_info_chunk(id, &bytes, &mut info).ok()?;
                        }
                        Some(())
                    })?;
                    tags.push(info.build());
                }
            }
            b"id3 " | b"ID3 " => {
                let mut bytes = Vec::new();
                source.take(end - start).read_to_end(&mut bytes).ok()?;
                let stream =
                    MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
                if let Ok(mut reader) = Id3v2Reader::try_new(stream, Default::default())
                    && let Ok(result) = reader.read_all()
                {
                    tags.push(result.revision);
                }
            }
            _ => {}
        }
        Some(())
    })?;
    selected_tags(tags.metadata(), Some(0))
}

fn chunks(
    source: &mut dyn MediaSource,
    mut offset: u64,
    limit: u64,
    mut read: impl FnMut(&mut dyn MediaSource, [u8; 4], u64, u64) -> Option<()>,
) -> Option<()> {
    while limit - offset >= 8 {
        source.seek(SeekFrom::Start(offset)).ok()?;
        let mut header = [0; 8];
        source.read_exact(&mut header).ok()?;
        let length = u64::from(u32::from_le_bytes(header[4..].try_into().ok()?));
        let start = offset + 8;
        let end = start + length;
        if end > limit {
            break;
        }
        read(source, header[..4].try_into().ok()?, start, end)?;
        offset = (end + (length & 1)).min(limit);
    }
    Some(())
}
