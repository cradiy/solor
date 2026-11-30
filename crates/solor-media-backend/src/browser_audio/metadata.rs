use anyhow::Result;
use solor_io::{FileHandle, FileReader};
use solor_media_core::TrackMetadata;
use std::io::{Cursor, SeekFrom};
use symphonia::core::{
    common::Limit, formats::TrackType, io::MediaSourceStream, meta::MetadataOptions,
};

const PROBE_BYTES: usize = 64 * 1024;
const MAX_BYTES: usize = crate::MAX_COVER_BYTES + PROBE_BYTES;

pub(super) async fn read(file: FileHandle) -> Result<Option<TrackMetadata>> {
    let mut reader = file.open_read().await?;
    let mut bytes = Vec::new();
    extend_prefix(&mut reader, &mut bytes, 8).await?;
    if matches!(
        bytes.get(4..8),
        Some(b"ftyp" | b"moov" | b"meta" | b"free" | b"skip" | b"wide" | b"mdat")
    ) {
        return Ok(probe(mp4_metadata(&mut reader).await?));
    }
    extend_prefix(&mut reader, &mut bytes, PROBE_BYTES).await?;
    if bytes.starts_with(b"ID3")
        && let Some(header) = bytes.get(..10)
    {
        if !header[6..10].iter().all(|byte| *byte < 128) {
            return Ok(None);
        }
        let size = header[6..10]
            .iter()
            .fold(0usize, |size, byte| (size << 7) | usize::from(*byte));
        let footer = if header[3] == 4 && header[5] & 0x10 != 0 {
            10
        } else {
            0
        };
        extend_prefix(&mut reader, &mut bytes, 10 + size + footer + PROBE_BYTES).await?;
    } else if bytes.starts_with(b"fLaC") {
        let mut block = 4;
        loop {
            extend_prefix(&mut reader, &mut bytes, block + 4).await?;
            let Some(header) = bytes.get(block..block + 4) else {
                return Ok(None);
            };
            let last = header[0] & 0x80 != 0;
            let len = u32::from_be_bytes([0, header[1], header[2], header[3]]) as usize;
            block += 4 + len;
            if last {
                extend_prefix(&mut reader, &mut bytes, block + PROBE_BYTES).await?;
                break;
            }
            if block >= MAX_BYTES {
                return Ok(None);
            }
        }
    }
    Ok(probe(bytes))
}

async fn mp4_metadata(reader: &mut FileReader) -> Result<Vec<u8>> {
    let file_len = reader.seek(SeekFrom::End(0)).await?;
    let mut offset = 0;
    let mut bytes = Vec::new();
    let mut file_type = false;
    let mut movie = false;
    while file_len - offset >= 8 {
        reader.seek(SeekFrom::Start(offset)).await?;
        let mut header = [0; 16];
        reader.read_exact(&mut header[..8]).await?;
        let (size, header_len) = match u32::from_be_bytes(header[..4].try_into()?) {
            0 => (file_len - offset, 8),
            1 if file_len - offset >= 16 => {
                reader.read_exact(&mut header[8..]).await?;
                (u64::from_be_bytes(header[8..].try_into()?), 16)
            }
            1 => return Ok(Vec::new()),
            size => (u64::from(size), 8),
        };
        if size < header_len as u64 || size > file_len - offset {
            return Ok(Vec::new());
        }
        if file_type && movie && matches!(&header[4..8], b"moof" | b"mdat") {
            break;
        }
        if matches!(&header[4..8], b"ftyp" | b"moov" | b"meta") {
            let size = usize::try_from(size)?;
            bytes.try_reserve_exact(size)?;
            let end = bytes.len() + size;
            bytes.extend_from_slice(&header[..header_len]);
            // Keep complete metadata boxes for the demuxer. No audio packets are read.
            while bytes.len() < end {
                let Some(chunk) = reader
                    .read_chunk_with_limit((end - bytes.len()).min(4 * PROBE_BYTES))
                    .await?
                else {
                    return Ok(Vec::new());
                };
                bytes.extend_from_slice(&chunk);
            }
            file_type |= &header[4..8] == b"ftyp";
            movie |= &header[4..8] == b"moov";
        }
        offset += size;
    }
    Ok(if file_type && movie {
        bytes
    } else {
        Vec::new()
    })
}

fn probe(bytes: Vec<u8>) -> Option<TrackMetadata> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let options = MetadataOptions::default()
        .limit_tag_bytes(Limit::Maximum(PROBE_BYTES))
        .limit_visual_bytes(Limit::Maximum(crate::MAX_COVER_BYTES));
    let mut format = symphonia::default::get_probe()
        .probe(&Default::default(), stream, Default::default(), options)
        .ok()?;
    let track = format.default_track(TrackType::Audio)?.id;
    let mut tags = TrackMetadata::default();
    crate::audio_metadata::read(format.metadata(), track, &mut tags);
    (tags.title.is_some()
        || tags.album.is_some()
        || !tags.artists.is_empty()
        || tags.cover.is_some())
    .then_some(tags)
}

async fn extend_prefix(reader: &mut FileReader, bytes: &mut Vec<u8>, end: usize) -> Result<()> {
    let end = end.min(MAX_BYTES);
    while bytes.len() < end {
        let Some(chunk) = reader
            .read_chunk_with_limit((end - bytes.len()).min(4 * PROBE_BYTES))
            .await?
        else {
            break;
        };
        bytes.extend_from_slice(&chunk);
    }
    Ok(())
}
