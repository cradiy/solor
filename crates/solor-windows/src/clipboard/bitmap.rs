use anyhow::{Context, Result, ensure};

const FILE_HEADER: usize = 14;

// Clipboard DIBs pack the pixels immediately after the header, masks and palette.
fn layout(dib: &[u8]) -> Result<(usize, usize)> {
    ensure!(dib.len() >= 40, "truncated clipboard bitmap");
    let field = |i| u32::from_le_bytes([dib[i], dib[i + 1], dib[i + 2], dib[i + 3]]);
    let header = field(0);
    let width = field(4) as i32;
    let height = field(8) as i32;
    let bits = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = field(16);
    ensure!(
        matches!(header, 40 | 52 | 56 | 108 | 124)
            && width > 0
            && height != 0
            && dib[12..14] == [1, 0]
            && matches!(bits, 1 | 4 | 8 | 16 | 24 | 32)
            && (compression == 0 || (compression == 3 && matches!(bits, 16 | 32))),
        "unsupported clipboard bitmap"
    );
    let colors = match field(32) {
        0 if bits <= 8 => 1 << bits,
        n => n,
    };
    let masks = if header == 40 && compression == 3 {
        12
    } else {
        0
    };
    let offset = u64::from(header) + masks + u64::from(colors) * 4;
    let stride = (width as u64 * u64::from(bits)).div_ceil(32) * 4;
    let end = offset
        .checked_add(stride * u64::from(height.unsigned_abs()))
        .context("bitmap size overflow")?;
    ensure!(end <= dib.len() as u64, "truncated clipboard pixels");
    Ok((offset as usize, end as usize))
}

pub(super) fn dib(bmp: &[u8]) -> Result<&[u8]> {
    let dib = bmp.get(FILE_HEADER..).context("missing BMP file header")?;
    let (offset, end) = layout(dib)?;
    let pixels = u32::from_le_bytes(bmp[10..14].try_into()?) as usize;
    ensure!(
        &bmp[..2] == b"BM" && pixels == offset + FILE_HEADER,
        "expected packed BMP pixels"
    );
    Ok(&dib[..end])
}

pub(super) fn bmp(dib: &[u8], limit: usize) -> Result<Vec<u8>> {
    let (offset, end) = layout(dib)?;
    let size = end.checked_add(FILE_HEADER).context("BMP size overflow")?;
    ensure!(size <= limit, "clipboard bitmap exceeds the byte limit");
    let len = u32::try_from(size)?;
    let mut bmp = Vec::with_capacity(size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&len.to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&u32::try_from(offset + FILE_HEADER)?.to_le_bytes());
    bmp.extend_from_slice(&dib[..end]);
    Ok(bmp)
}
