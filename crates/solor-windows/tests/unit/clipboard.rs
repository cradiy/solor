use super::*;

#[test]
fn html_offsets_and_limits_count_only_fragment_bytes() -> Result<()> {
    let fragment = "<b>中文</b>";
    let html = html::encode(fragment.as_bytes())?;
    let read = |limit| decode("text/html", html.as_bytes(), Some(limit));
    assert_eq!(read(fragment.len())?.bytes, fragment.as_bytes());
    assert!(read(fragment.len() - 1).is_err());
    assert!(html::fragment(b"StartFragment:50\r\nEndFragment:10\r\n").is_err());
    Ok(())
}

#[test]
fn bitmap_masks_and_row_alignment_exclude_allocator_padding() -> Result<()> {
    let mut dib = [0u8; 64];
    dib[0] = 40;
    dib[4] = 1;
    dib[8..12].copy_from_slice(&(-1i32).to_le_bytes());
    dib[12] = 1;
    dib[14] = 16;
    dib[16] = 3;
    dib[40..52].copy_from_slice(&[0, 248, 0, 0, 224, 7, 0, 0, 31, 0, 0, 0]);
    dib[52..56].copy_from_slice(&[0, 248, 0, 0]);
    let bmp = bitmap::bmp(&dib, 70)?;
    assert_eq!(bmp[10..14], 66u32.to_le_bytes());
    assert_eq!(bitmap::dib(&bmp)?, &dib[..56]);
    assert!(bitmap::bmp(&dib[..55], usize::MAX).is_err());
    Ok(())
}
