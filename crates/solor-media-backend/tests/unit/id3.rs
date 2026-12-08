use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct CountReads {
    file: Cursor<Vec<u8>>,
    bytes: Arc<AtomicUsize>,
}

impl Read for CountReads {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        self.bytes.fetch_add(n, Ordering::Relaxed);
        Ok(n)
    }
}

impl Seek for CountReads {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

impl MediaSource for CountReads {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.file.get_ref().len() as u64)
    }
}

#[test]
fn oversized_front_cover_is_skipped_and_smaller_cover_and_following_tags_survive()
-> anyhow::Result<()> {
    fn size(n: usize) -> [u8; 4] {
        [21, 14, 7, 0].map(|shift| ((n >> shift) & 127) as u8)
    }
    let large = 1024 * 1024;
    for version in [3, 4] {
        let mut file = vec![b'I', b'D', b'3', version, 0, 0, 0, 0, 0, 0];
        let mut frame = |id: &[u8; 4], data: &[u8], padding: usize| {
            let n = data.len() + padding;
            file.extend_from_slice(id);
            file.extend(if version == 3 {
                (n as u32).to_be_bytes()
            } else {
                size(n)
            });
            file.extend([0, 0]);
            file.extend(data);
            file.resize(file.len() + padding, 0);
        };
        frame(b"TIT2", b"\0Title", 0);
        frame(b"APIC", b"\0image/png\0\x03\0\x89PNG\r\n\x1a\n", large);
        frame(b"APIC", b"\0image/png\0\x04Back\0\x89PNG\r\n\x1a\n", 0);
        frame(b"TPE1", b"\0Artist", 0);
        let tag_size = size(file.len() - 10);
        file[6..10].copy_from_slice(&tag_size);
        // MPEG-1 Layer III, 128 kbit/s, 44.1 kHz.
        for _ in 0..10 {
            file.extend([0xff, 0xfb, 0x90, 0]);
            file.resize(file.len() + 413, 0);
        }
        let bytes = Arc::<AtomicUsize>::default();
        let source = CountReads {
            file: Cursor::new(file),
            bytes: bytes.clone(),
        };
        let mut format = PROBE.probe(
            &Default::default(),
            MediaSourceStream::new(Box::new(source), Default::default()),
            Default::default(),
            MetadataOptions::default().limit_visual_bytes(Limit::Maximum(8)),
        )?;
        let mut tags = solor_media_core::TrackMetadata::default();
        crate::audio_metadata::read(format.metadata(), None, &mut tags);
        assert_eq!(tags.title.as_deref(), Some("Title"));
        assert_eq!(tags.artists, ["Artist"]);
        assert_eq!(tags.cover.as_deref(), Some(&b"\x89PNG\r\n\x1a\n"[..]));
        assert!(format.next_packet()?.is_some());
        assert!(bytes.load(Ordering::Relaxed) < large / 2);
    }
    Ok(())
}
