use super::Mp4Metadata;

fn atom(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let size = (8 + data.len() as u32).to_be_bytes();
    [size.as_slice(), name, data].concat()
}

#[test]
fn overlapping_reads_find_the_movie_after_a_large_media_extent() {
    let ftyp = atom(b"ftyp", b"isom\0\0\0\0isom");
    let extent = 1u64 << 33;
    let start = ftyp.len() as u64 + extent;
    let head = [ftyp.as_slice(), b"\0\0\0\x01mdat", &extent.to_be_bytes()].concat();
    let title = atom(b"data", b"\0\0\0\x01\0\0\0\0Meadow");
    let list = atom(b"ilst", &atom(b"\xa9nam", &title));
    let meta = atom(b"meta", &[&[0; 4][..], &list].concat());
    let mut header = [0; 100];
    header[12..16].copy_from_slice(&1000u32.to_be_bytes());
    let movie = atom(
        b"moov",
        &[atom(b"mvhd", &header), atom(b"udta", &meta)].concat(),
    );

    let mut tags = Mp4Metadata::new(start + movie.len() as u64, 512);
    for (i, bytes) in head.chunks(3).enumerate() {
        tags.push((i * 3) as u64, bytes);
    }
    tags.push(start, &movie[..13]);
    tags.push(start + 7, &movie[7..]);
    assert_eq!(tags.video().unwrap().title.as_deref(), Some("Meadow"));
}
