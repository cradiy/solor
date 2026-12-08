//! Asynchronous metadata reads from browser file handles.
use crate::TrackMetadata;
use anyhow::{Context as _, Result};
use solor_io::{FileHandle, FileReader};
use std::{
    collections::BTreeMap,
    io::{self, Cursor, Read, Seek, SeekFrom},
    sync::Mutex,
};
use symphonia::core::{
    common::Limit,
    formats::TrackType,
    io::{MediaSource, MediaSourceStream},
    meta::MetadataOptions,
};

mod wave;

const READ_CHUNK: usize = 256 * 1024;

/// Reads tags for the default audio track of a browser file.
pub async fn audio(file: FileHandle) -> Result<Option<TrackMetadata>> {
    read(file, TrackType::Audio).await
}

/// Reads tags for the default video track of a browser file.
pub async fn video(file: FileHandle) -> Result<Option<TrackMetadata>> {
    read(file, TrackType::Video).await
}

async fn read(file: FileHandle, track_type: TrackType) -> Result<Option<TrackMetadata>> {
    let mut reader = file.open_read().await?;
    let mut header = [0; 8];
    if let Err(error) = reader.read_exact(&mut header).await {
        if error
            .downcast_ref::<io::Error>()
            .is_some_and(|e| e.kind() == io::ErrorKind::UnexpectedEof)
        {
            return Ok(None);
        }
        return Err(error);
    }
    if matches!(
        &header[4..8],
        b"ftyp" | b"moov" | b"meta" | b"free" | b"skip" | b"wide" | b"mdat"
    ) {
        return Ok(probe(
            Box::new(Cursor::new(mp4_metadata(&mut reader).await?)),
            track_type,
        ));
    }
    read_tags(reader, &header[..4] == b"RIFF", track_type).await
}

async fn read_tags(
    mut reader: FileReader,
    riff: bool,
    track_type: TrackType,
) -> Result<Option<TrackMetadata>> {
    let len = reader.seek(SeekFrom::End(0)).await?;
    let mut blocks = BTreeMap::new();
    let mut offset = 0;
    loop {
        reader.seek(SeekFrom::Start(offset)).await?;
        let limit = (len - offset).min(READ_CHUNK as u64) as usize;
        let mut bytes = vec![0; limit];
        reader
            .read_exact(&mut bytes)
            .await
            .context("file changed during media metadata read")?;
        blocks.insert(offset, bytes);

        // Symphonia is synchronous. On a cache miss, fetch the required file
        // block asynchronously and restart probing against the expanded cache.
        let missing = Mutex::new(None);
        let input = Box::new(CachedFile {
            blocks: &blocks,
            len,
            missing: &missing,
            position: 0,
        });
        let tags = if riff {
            wave::read(input, track_type)
        } else {
            probe(input, track_type)
        };
        let Some(next) = missing.into_inner().unwrap() else {
            return Ok(tags);
        };
        offset = next;
    }
}

struct CachedFile<'a> {
    blocks: &'a BTreeMap<u64, Vec<u8>>,
    len: u64,
    missing: &'a Mutex<Option<u64>>,
    position: u64,
}

impl Read for CachedFile<'_> {
    fn read(&mut self, target: &mut [u8]) -> io::Result<usize> {
        if self.position >= self.len || target.is_empty() {
            return Ok(0);
        }
        let offset = self.position / READ_CHUNK as u64 * READ_CHUNK as u64;
        let Some(block) = self.blocks.get(&offset) else {
            self.missing.lock().unwrap().get_or_insert(offset);
            return Err(io::ErrorKind::WouldBlock.into());
        };
        let slice = &block[(self.position - offset) as usize..];
        let count = target.len().min(slice.len());
        target[..count].copy_from_slice(&slice[..count]);
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for CachedFile<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        let position = match position {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        };
        self.position = position.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

impl MediaSource for CachedFile<'_> {
    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }

    fn is_seekable(&self) -> bool {
        true
    }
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
                    .read_chunk_with_limit((end - bytes.len()).min(READ_CHUNK))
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

fn probe(source: Box<dyn MediaSource + '_>, track_type: TrackType) -> Option<TrackMetadata> {
    let stream = MediaSourceStream::new(source, Default::default());
    let options =
        MetadataOptions::default().limit_visual_bytes(Limit::Maximum(super::MAX_COVER_BYTES));
    let mut format = super::PROBE
        .probe(&Default::default(), stream, Default::default(), options)
        .ok()?;
    let track = format.default_track(track_type).map(|track| track.id);
    selected_tags(format.metadata(), track)
}

fn selected_tags(
    metadata: symphonia::core::meta::Metadata<'_>,
    track: Option<u32>,
) -> Option<TrackMetadata> {
    let mut tags = TrackMetadata::default();
    super::read(metadata, track, &mut tags);
    (tags.title.is_some()
        || tags.album.is_some()
        || !tags.artists.is_empty()
        || tags.cover.is_some())
    .then_some(tags)
}
