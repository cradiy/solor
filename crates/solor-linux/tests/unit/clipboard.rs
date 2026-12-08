use super::*;
use std::rc::Rc;

#[test]
fn counts_utf8_bytes_across_pipe_reads() -> Result<()> {
    let focus = Rc::new(());
    for limit in [Some(6), Some(5), None] {
        let mut transfers = Transfers::default();
        let (fd, mut result) = transfers.read(Some(Rc::downgrade(&focus)), limit)?;
        let mut writer = File::from(fd);
        for part in ["你", "好"] {
            writer.write_all(part.as_bytes())?;
            transfers.progress(&[0]);
        }
        if limit == Some(5) {
            assert!(result.try_recv()?.unwrap().is_err());
        } else {
            drop(writer);
            transfers.progress(&[0]);
            assert_eq!(result.try_recv()?.unwrap()?, "你好".as_bytes());
        }
    }
    Ok(())
}

#[test]
fn selects_layer_bytes_or_plain_text_from_the_same_offer() -> Result<()> {
    use super::super::{OfferFormats, SelectionData};
    use solor::clipboard::ClipboardData;
    let formats = OfferFormats::default();
    let layers = "application/vnd.example.layers";
    let plain = "text/plain;charset=utf-8";
    formats.offer(plain.into());
    formats.offer(layers.into());
    let payload = [0xff, 0, 2, 1];
    let source = SelectionData(vec![
        ClipboardData::new(layers, payload.to_vec()),
        ClipboardData::text("图层"),
    ]);
    for (preferences, expected, bytes) in [
        (vec![layers, "text/plain"], layers, payload.as_slice()),
        (vec!["text/plain", layers], plain, "图层".as_bytes()),
    ] {
        let (requested, wire_type) = formats.preferred(&preferences).unwrap();
        assert_eq!(requested, preferences[0]);
        assert_eq!(wire_type, expected);
        let mut transfers = Transfers::default();
        let (writer, mut result) = transfers.read(None, Some(bytes.len()))?;
        transfers.write(writer, source.get(&wire_type).unwrap().bytes.clone())?;
        transfers.progress(&[1]);
        transfers.progress(&[0]);
        transfers.progress(&[0]);
        assert_eq!(result.try_recv()?.unwrap()?, bytes);
    }
    Ok(())
}
