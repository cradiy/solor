use super::{TrackMetadata, probe};
use std::io::Cursor;
use symphonia::core::formats::TrackType;

/// Collects complete MP4 metadata boxes from file ranges without retaining media packets.
pub struct Mp4Metadata {
    length: u64,
    limit: usize,
    offset: u64,
    bytes: Vec<u8>,
    complete: usize,
    needed: usize,
    file_type: bool,
    movie: bool,
}

impl Mp4Metadata {
    /// `limit` bounds the total bytes retained for probing.
    pub fn new(length: u64, limit: usize) -> Self {
        Self {
            length,
            limit,
            offset: 0,
            bytes: Vec::new(),
            complete: 0,
            needed: 8,
            file_type: false,
            movie: false,
        }
    }

    pub(super) fn next(&self) -> Option<(u64, usize)> {
        (self.needed != 0 && self.needed as u64 <= self.length - self.offset)
            .then_some((self.offset, self.needed))
    }

    /// Accepts overlapping ranges in file order. Gaps spanning skipped media data are fine.
    pub fn push(&mut self, start: u64, bytes: &[u8]) {
        while let Some((offset, needed)) = self.next() {
            let Some(index) = offset
                .checked_sub(start)
                .and_then(|n| usize::try_from(n).ok())
            else {
                return;
            };
            if index >= bytes.len() {
                return;
            }
            let n = needed.min(bytes.len() - index);
            if n > self.limit - self.bytes.len() || self.bytes.try_reserve(n).is_err() {
                self.needed = 0;
                return;
            }
            self.bytes.extend_from_slice(&bytes[index..index + n]);
            self.offset += n as u64;
            self.needed -= n;
            if self.needed == 0 {
                self.advance();
            }
        }
    }

    fn advance(&mut self) {
        let current = &self.bytes[self.complete..];
        let remaining = self.length - self.offset;
        let size = match u32::from_be_bytes(current[..4].try_into().unwrap()) {
            0 => remaining + current.len() as u64,
            1 if current.len() == 8 => {
                self.needed = 8;
                return;
            }
            1 => u64::from_be_bytes(current[8..16].try_into().unwrap()),
            size => u64::from(size),
        };
        let Some(rest) = size
            .checked_sub(current.len() as u64)
            .filter(|n| *n <= remaining)
        else {
            return;
        };
        let kind = &current[4..8];
        if self.file_type && self.movie && matches!(kind, b"moof" | b"mdat") {
            return;
        }
        if matches!(kind, b"ftyp" | b"moov" | b"meta") {
            if rest > 0 {
                if rest <= (self.limit - self.bytes.len()) as u64 {
                    self.needed = rest as usize;
                }
                return;
            }
            self.file_type |= kind == b"ftyp";
            self.movie |= kind == b"moov";
            self.complete = self.bytes.len();
        } else {
            self.bytes.truncate(self.complete);
            self.offset += rest;
        }
        self.needed = 8;
    }

    pub(super) fn finish(mut self, track_type: TrackType) -> Option<TrackMetadata> {
        if !self.file_type || !self.movie {
            return None;
        }
        self.bytes.truncate(self.complete);
        probe(Box::new(Cursor::new(self.bytes)), track_type)
    }

    /// Returns tags for the default video track if its movie box was received.
    pub fn video(self) -> Option<TrackMetadata> {
        self.finish(TrackType::Video)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mp4.rs"]
mod tests;
