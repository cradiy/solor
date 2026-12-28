//! Win32 sends composition data synchronously, before the UI drains its event queue.
#![allow(unsafe_code)]

use std::{cell::Cell, ptr::null_mut};

use solor::text::{CaretBounds, Preedit, TextInputEvent, TextSelection};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    UI::{
        HiDpi::GetDpiForWindow,
        Input::{Ime::*, KeyboardAndMouse::GetFocus},
    },
};

#[derive(Default)]
pub(super) struct Ime {
    session: Cell<Option<u64>>,
    composing: Cell<bool>,
    caret: Cell<Option<(CaretBounds, u32)>>,
}

impl Ime {
    pub(super) fn composing(&self) -> bool {
        self.composing.get()
    }

    pub(super) fn sync(&self, hwnd: HWND, session: Option<u64>) -> Option<u64> {
        let old = self.session.get();
        if old == session {
            return None;
        }
        // IMM may re-enter the window procedure during cancellation. Do not
        // attribute those messages to the editor receiving focus.
        self.session.set(None);
        self.caret.set(None);
        let cancel = self.composing.take();
        // SAFETY: The HWND belongs to this thread. The default context is
        // shared, so only the focused HWND may cancel an active composition.
        unsafe {
            if cancel
                && GetFocus() == hwnd
                && let Some(ctx) = Context::get(hwnd)
            {
                ImmNotifyIME(ctx.handle, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
            }
            if old.is_some() != session.is_some() {
                ImmAssociateContextEx(
                    hwnd,
                    null_mut(),
                    if session.is_some() { IACE_DEFAULT } else { 0 },
                );
            }
        }
        self.session.set(session);
        old.filter(|_| cancel)
    }

    pub(super) fn caret(&self, hwnd: HWND, bounds: Option<CaretBounds>) {
        if self.session.get().is_none() {
            return;
        }
        // SAFETY: The owning window is live on this UI thread.
        let next = bounds.map(|b| (b, unsafe { GetDpiForWindow(hwnd) }));
        if self.caret.replace(next) != next && self.composing.get() {
            self.position(hwnd);
        }
    }

    fn position(&self, hwnd: HWND) {
        let Some((caret, dpi)) = self.caret.get() else {
            return;
        };
        let Some(ctx) = Context::get(hwnd) else {
            return;
        };
        let scale = |value: solor::Pixels| (value.get() * dpi as f32 / 96.).round() as i32;
        let at = POINT {
            x: scale(caret.origin.x),
            y: scale(caret.origin.y),
        };
        let area = RECT {
            left: at.x,
            top: at.y,
            right: scale(caret.origin.x + caret.size.width).max(at.x.saturating_add(1)),
            bottom: scale(caret.origin.y + caret.size.height).max(at.y.saturating_add(1)),
        };
        // SAFETY: IMM borrows the forms synchronously in client device pixels.
        unsafe {
            ImmSetCompositionWindow(
                ctx.handle,
                &COMPOSITIONFORM {
                    dwStyle: CFS_POINT,
                    ptCurrentPos: at,
                    ..Default::default()
                },
            );
            ImmSetCandidateWindow(
                ctx.handle,
                &CANDIDATEFORM {
                    dwIndex: 0,
                    dwStyle: CFS_EXCLUDE,
                    ptCurrentPos: at,
                    rcArea: area,
                },
            );
        }
    }

    pub(super) fn start(&self, hwnd: HWND) {
        if self.session.get().is_some() {
            self.composing.set(true);
            self.position(hwnd);
        }
    }

    pub(super) fn end(&self, send: impl FnOnce(u64, TextInputEvent)) {
        if self.composing.take()
            && let Some(session) = self.session.get()
        {
            send(session, cancel_preedit());
        }
    }

    pub(super) fn composition(
        &self,
        hwnd: HWND,
        flags: u32,
        send: impl FnMut(u64, TextInputEvent),
    ) {
        let Some(session) = self.session.get() else {
            return;
        };
        if flags == 0 {
            self.end(send);
            return;
        }
        let Some(ctx) = Context::get(hwnd) else {
            return;
        };
        let result = (flags & GCS_RESULTSTR != 0)
            .then(|| ctx.string(GCS_RESULTSTR))
            .flatten();
        let composition = (flags & (GCS_COMPSTR | GCS_CURSORPOS) != 0)
            .then(|| {
                let text = ctx.string(GCS_COMPSTR)?;
                // SAFETY: GCS_CURSORPOS returns the offset directly without a buffer.
                let offset =
                    unsafe { ImmGetCompositionStringW(ctx.handle, GCS_CURSORPOS, null_mut(), 0) };
                Some((text, offset))
            })
            .flatten();
        self.apply(session, result, composition, send);
    }

    fn apply(
        &self,
        session: u64,
        result: Option<String>,
        composition: Option<(String, i32)>,
        mut send: impl FnMut(u64, TextInputEvent),
    ) {
        // One message may finalize a prefix and start a new marked range.
        if let Some(text) = result {
            self.composing.set(false);
            send(
                session,
                if text.is_empty() {
                    cancel_preedit()
                } else {
                    TextInputEvent::Commit(text)
                },
            );
        }
        if let Some((text, offset)) = composition {
            self.composing.set(!text.is_empty());
            send(session, preedit(text, offset));
        }
    }
}

pub(super) fn cancel_preedit() -> TextInputEvent {
    TextInputEvent::Preedit(Preedit {
        text: String::new(),
        selection: None,
    })
}

fn preedit(text: String, offset: i32) -> TextInputEvent {
    let mut remaining = usize::try_from(offset).unwrap_or(usize::MAX);
    let mut byte = 0;
    for ch in text.chars() {
        if remaining < ch.len_utf16() {
            break;
        }
        remaining -= ch.len_utf16();
        byte += ch.len_utf8();
    }
    let selection = Some(TextSelection::caret(byte));
    TextInputEvent::Preedit(Preedit { text, selection })
}

struct Context {
    hwnd: HWND,
    handle: HIMC,
}

impl Context {
    fn get(hwnd: HWND) -> Option<Self> {
        // SAFETY: Called only on the window thread. Drop releases the matching borrow.
        let handle = unsafe { ImmGetContext(hwnd) };
        (!handle.is_null()).then(|| Self { hwnd, handle })
    }

    fn string(&self, kind: IME_COMPOSITION_STRING) -> Option<String> {
        // SAFETY: Both lengths are bytes. The first call sizes the UTF-16 buffer,
        // and the second may write at most that many bytes before returning.
        unsafe {
            let bytes =
                u32::try_from(ImmGetCompositionStringW(self.handle, kind, null_mut(), 0)).ok()?;
            if bytes == 0 {
                return Some(String::new());
            }
            let mut units = vec![0u16; (bytes as usize).div_ceil(2)];
            let written = usize::try_from(ImmGetCompositionStringW(
                self.handle,
                kind,
                units.as_mut_ptr().cast(),
                bytes,
            ))
            .ok()?;
            Some(String::from_utf16_lossy(units.get(..written / 2)?))
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: This is the same window and context returned by ImmGetContext.
        unsafe {
            ImmReleaseContext(self.hwnd, self.handle);
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/ime.rs"]
mod tests;
