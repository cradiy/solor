//! Asynchronous metadata reads from browser file handles.
use crate::TrackMetadata;
use anyhow::{Context as _, Result};
use solor_io::{FileHandle, FileReader};
use std::{
    collections::BTreeMap,
    io::{self, Read, Seek, SeekFrom},
    sync::Mutex,
};
use symphonia::core::{formats::TrackType, io::MediaSource};

use super::{Mp4Metadata, probe, selected_tags};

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
        let len = reader.seek(SeekFrom::End(0)).await?;
        let mut tags = Mp4Metadata::new(len, usize::MAX);
        tags.push(0, &header);
        let mut position = len;
        while let Some((offset, size)) = tags.next() {
            if position != offset {
                reader.seek(SeekFrom::Start(offset)).await?;
            }
            let Some(chunk) = reader.read_chunk_with_limit(size.min(READ_CHUNK)).await? else {
                break;
            };
            tags.push(offset, &chunk);
            position = offset + chunk.len() as u64;
        }
        return Ok(tags.finish(track_type));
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
