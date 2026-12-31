//! System clipboard integration via `UIPasteboard`.
use anyhow::{Result, ensure};
use objc2::rc::Retained;
use objc2_foundation::{NSData, NSString};
use objc2_ui_kit::UIPasteboard;
use solor::clipboard::{
    ClipboardData, ClipboardDataRead, ClipboardRead, ClipboardText, ClipboardWrite,
    PlatformClipboard, STYLED_TEXT_MIME, StyledClipboardRead,
};

const SOLOR_STYLED_PASTEBOARD_TYPE: &str = "org.solor.styled-text";

/// The general iOS pasteboard (`UIPasteboard.generalPasteboard`).
pub struct IosClipboard;

fn pasteboard_type(mime: &str) -> Retained<NSString> {
    match mime {
        "text/plain" => NSString::from_str("public.utf8-plain-text"),
        STYLED_TEXT_MIME => NSString::from_str(SOLOR_STYLED_PASTEBOARD_TYPE),
        other => NSString::from_str(other),
    }
}

impl PlatformClipboard for IosClipboard {
    fn write_data(&self, formats: Vec<ClipboardData>) -> Result<ClipboardWrite> {
        let pasteboard = UIPasteboard::generalPasteboard();
        for data in formats {
            if data.mime == "text/plain"
                && let Ok(text) = std::str::from_utf8(&data.bytes)
            {
                let ns_text = NSString::from_str(text);
                #[allow(unsafe_code)]
                // SAFETY: `generalPasteboard` is accessed on the UI thread with a valid `NSString`.
                unsafe {
                    pasteboard.setString(Some(&ns_text));
                }
            } else {
                let ty = pasteboard_type(&data.mime);
                let ns_data = NSData::with_bytes(&data.bytes);
                pasteboard.setData_forPasteboardType(&ns_data, &ty);
            }
        }
        Ok(Box::pin(std::future::ready(Ok(()))))
    }

    fn read_data(&self, formats: &[&str], limit: Option<usize>) -> Result<ClipboardDataRead> {
        let pasteboard = UIPasteboard::generalPasteboard();
        for &mime in formats {
            if mime == "text/plain" {
                #[allow(unsafe_code)]
                // SAFETY: Reading `UIPasteboard.string` returns an optional `NSString`.
                let value = unsafe { pasteboard.string() }.map(|s| s.to_string());
                if let Some(text) = value {
                    let bytes = text.into_bytes();
                    ensure!(
                        limit.is_none_or(|n| bytes.len() <= n),
                        "clipboard representation exceeds the byte limit"
                    );
                    return Ok(Box::pin(std::future::ready(Ok(Some(ClipboardData::new(
                        mime, bytes,
                    ))))));
                }
            }
            let ty = pasteboard_type(mime);
            if let Some(data) = pasteboard.dataForPasteboardType(&ty) {
                ensure!(
                    limit.is_none_or(|n| data.length() <= n),
                    "clipboard representation exceeds the byte limit"
                );
                return Ok(Box::pin(std::future::ready(Ok(Some(ClipboardData::new(
                    mime,
                    data.to_vec(),
                ))))));
            }
        }
        Ok(Box::pin(std::future::ready(Ok(None))))
    }

    fn write_text(&self, text: String) -> Result<()> {
        let pasteboard = UIPasteboard::generalPasteboard();
        let ns_text = NSString::from_str(&text);
        #[allow(unsafe_code)]
        // SAFETY: Setting `UIPasteboard.string` copies the UTF-8 string into the general pasteboard.
        unsafe {
            pasteboard.setString(Some(&ns_text));
        }
        Ok(())
    }

    fn read_text(&self, max_bytes: Option<usize>) -> Result<ClipboardRead> {
        let pasteboard = UIPasteboard::generalPasteboard();
        #[allow(unsafe_code)]
        // SAFETY: Reading `UIPasteboard.string` returns an optional `NSString`.
        let value = unsafe { pasteboard.string() }.map(|s| s.to_string());
        if let (Some(limit), Some(text)) = (max_bytes, value.as_ref()) {
            ensure!(text.len() <= limit, "clipboard text exceeds {limit} bytes");
        }
        Ok(Box::pin(std::future::ready(Ok(value))))
    }

    fn write_styled(
        &self,
        fragment: solor::text::StyledText,
        limit: Option<usize>,
    ) -> Result<ClipboardWrite> {
        let data = fragment.encode_clipboard()?;
        ensure!(
            limit.is_none_or(|n| data.len() <= n),
            "styled clipboard offer exceeds the byte limit"
        );
        self.write_data(vec![
            ClipboardData::text(fragment.text()),
            ClipboardData::new(STYLED_TEXT_MIME, data),
        ])
    }

    fn read_styled(&self, limit: Option<usize>) -> Result<StyledClipboardRead> {
        let pasteboard = UIPasteboard::generalPasteboard();
        let styled_type = NSString::from_str(SOLOR_STYLED_PASTEBOARD_TYPE);
        if let Some(value) = pasteboard.dataForPasteboardType(&styled_type) {
            ensure!(
                limit.is_none_or(|n| value.length() <= n),
                "styled clipboard offer exceeds the byte limit"
            );
            let fragment =
                solor::text::StyledText::decode_clipboard(std::str::from_utf8(&value.to_vec())?)?;
            return Ok(Box::pin(std::future::ready(Ok(Some(
                ClipboardText::Styled(fragment),
            )))));
        }
        let read = self.read_text(limit)?;
        Ok(Box::pin(async move {
            Ok(read.await?.map(ClipboardText::Plain))
        }))
    }
}
