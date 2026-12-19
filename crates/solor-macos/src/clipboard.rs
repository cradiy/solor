//! System clipboard integration via `NSPasteboard`.
use anyhow::{Result, ensure};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString};
use objc2_foundation::{NSArray, NSData, NSString};
use objc2_uniform_type_identifiers::UTType;
use solor::clipboard::{
    ClipboardData, ClipboardDataRead, ClipboardRead, ClipboardText, ClipboardWrite,
    PlatformClipboard, STYLED_TEXT_MIME, StyledClipboardRead,
};

/// The general pasteboard, also available without an AppKit window.
pub struct MacClipboard;

fn pasteboard_type(mime: &str) -> Result<Retained<NSString>> {
    match mime {
        "text/plain" => Ok(NSString::from_str("public.utf8-plain-text")),
        STYLED_TEXT_MIME => Ok(NSString::from_str("org.solor.styled-text")),
        _ => UTType::typeWithMIMEType(&NSString::from_str(mime))
            .map(|ty| ty.identifier())
            .ok_or_else(|| anyhow::anyhow!("invalid clipboard MIME type: {mime}")),
    }
}

impl PlatformClipboard for MacClipboard {
    fn write_data(&self, formats: Vec<ClipboardData>) -> Result<ClipboardWrite> {
        let item = NSPasteboardItem::new();
        for data in formats {
            let ty = pasteboard_type(&data.mime)?;
            ensure!(
                item.setData_forType(&NSData::with_bytes(&data.bytes), &ty),
                "could not prepare clipboard item"
            );
        }
        let items = NSArray::from_slice(&[ProtocolObject::from_ref(&*item)]);
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        ensure!(
            pasteboard.writeObjects(&items),
            "could not publish clipboard item"
        );
        Ok(Box::pin(std::future::ready(Ok(()))))
    }

    fn read_data(&self, formats: &[&str], limit: Option<usize>) -> Result<ClipboardDataRead> {
        let pasteboard = NSPasteboard::generalPasteboard();
        for &mime in formats {
            if let Some(data) = pasteboard.dataForType(&*pasteboard_type(mime)?) {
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
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        let ns_text = NSString::from_str(&text);
        #[allow(unsafe_code)]
        // SAFETY: `NSPasteboardTypeString` is a static AppKit constant.
        let string_type = unsafe { NSPasteboardTypeString };
        ensure!(
            pasteboard.setString_forType(&ns_text, string_type),
            "NSPasteboard failed to write UTF-8 text"
        );
        Ok(())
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
        if let Some(value) = NSPasteboard::generalPasteboard()
            .dataForType(&NSString::from_str("org.solor.styled-text"))
        {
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

    fn read_text(&self, max_bytes: Option<usize>) -> Result<ClipboardRead> {
        let pasteboard = NSPasteboard::generalPasteboard();
        #[allow(unsafe_code)]
        // SAFETY: `NSPasteboardTypeString` is a static AppKit constant.
        let string_type = unsafe { NSPasteboardTypeString };
        let value = pasteboard
            .stringForType(string_type)
            .map(|ns| ns.to_string());
        if let (Some(limit), Some(text)) = (max_bytes, value.as_ref()) {
            ensure!(text.len() <= limit, "clipboard text exceeds {limit} bytes");
        }
        Ok(Box::pin(std::future::ready(Ok(value))))
    }
}
