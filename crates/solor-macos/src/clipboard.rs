//! System clipboard integration via `NSPasteboard`.
use anyhow::{Result, ensure};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;
use solor::clipboard::{
    ClipboardRead, ClipboardText, ClipboardWrite, PlatformClipboard, StyledClipboardRead,
};

pub(crate) struct MacClipboard;

impl PlatformClipboard for MacClipboard {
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
        self.write_text(fragment.text().to_owned())?;
        let pasteboard = NSPasteboard::generalPasteboard();
        ensure!(
            pasteboard.setString_forType(
                &NSString::from_str(&data),
                &NSString::from_str("org.solor.styled-text")
            ),
            "NSPasteboard failed to write styled text"
        );
        Ok(Box::pin(std::future::ready(Ok(()))))
    }

    fn read_styled(&self, limit: Option<usize>) -> Result<StyledClipboardRead> {
        if let Some(value) = NSPasteboard::generalPasteboard()
            .stringForType(&NSString::from_str("org.solor.styled-text"))
        {
            let data = value.to_string();
            ensure!(
                limit.is_none_or(|n| data.len() <= n),
                "styled clipboard offer exceeds the byte limit"
            );
            let fragment = solor::text::StyledText::decode_clipboard(&data)?;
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
