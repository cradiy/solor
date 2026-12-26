#![allow(unsafe_code)]

use std::{
    cell::{Cell, RefCell},
    ptr::null_mut,
};

use solor::{
    layout::Origin,
    platform::WindowEvent,
    pointer::{
        Modifiers, PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta,
    },
    px,
    style::Cursor,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::ScreenToClient,
    UI::{
        Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

pub(super) const MOUSE: PointerId = PointerId(1);

#[derive(Default)]
pub(super) struct Input {
    tracking: Cell<bool>,
    captured: Cell<bool>,
    cursor: Cell<Option<Cursor>>,
    keyboard: RefCell<crate::keyboard::Keyboard>,
}

impl Input {
    pub(super) fn cursor(&self, cursor: Cursor) {
        if self.cursor.replace(Some(cursor)) != Some(cursor) && self.tracking.get() {
            apply_cursor(cursor);
        }
    }

    pub(super) fn message(
        &self,
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        mut send: impl FnMut(WindowEvent),
    ) -> Option<LRESULT> {
        // SAFETY: Called synchronously by the window procedure for its own HWND.
        // Mouse tracking and coordinate conversion borrow stack data for one call.
        unsafe {
            match msg {
                WM_SETFOCUS | WM_KILLFOCUS => {
                    if msg == WM_KILLFOCUS {
                        self.keyboard.take();
                    }
                    send(WindowEvent::KeyboardFocus(msg == WM_SETFOCUS));
                    return None;
                }
                WM_SETCURSOR if lp as u16 == HTCLIENT as u16 => {
                    apply_cursor(self.cursor.get().unwrap_or(Cursor::Default));
                    return Some(1);
                }
                WM_MOUSELEAVE => {
                    self.tracking.set(false);
                    send(WindowEvent::Pointer(PointerInput::Leave(MOUSE)));
                }
                WM_CAPTURECHANGED => {
                    if self.captured.replace(false) {
                        send(WindowEvent::Pointer(PointerInput::Cancel(MOUSE)));
                    }
                }
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
                | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                    let mut at = POINT {
                        x: lp as i16 as i32,
                        y: (lp >> 16) as i16 as i32,
                    };
                    if matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL)
                        && ScreenToClient(hwnd, &mut at) == 0
                    {
                        return None;
                    }
                    let scale = GetDpiForWindow(hwnd) as f32 / 96.;
                    let sample = PointerSample {
                        id: MOUSE,
                        kind: PointerKind::Mouse,
                        modifiers: modifiers(),
                        position: Origin {
                            x: px(at.x as f32 / scale),
                            y: px(at.y as f32 / scale),
                        },
                    };
                    let event = match msg {
                        WM_MOUSEMOVE => {
                            if !self.tracking.get() {
                                let mut track = TRACKMOUSEEVENT {
                                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                    dwFlags: TME_LEAVE,
                                    hwndTrack: hwnd,
                                    dwHoverTime: 0,
                                };
                                self.tracking.set(TrackMouseEvent(&mut track) != 0);
                            }
                            PointerInput::Move(sample)
                        }
                        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                            let change = (wp >> 16) as i16 as f32 / WHEEL_DELTA as f32 * 48.;
                            let mut delta = ScrollDelta::default();
                            if msg == WM_MOUSEHWHEEL {
                                delta.x = px(change);
                            } else if sample.modifiers.shift {
                                delta.x = px(-change);
                            } else {
                                delta.y = px(-change);
                            }
                            PointerInput::Scroll(sample, delta)
                        }
                        _ => {
                            let button = match msg {
                                WM_LBUTTONDOWN | WM_LBUTTONUP => PointerButton::Primary,
                                WM_RBUTTONDOWN | WM_RBUTTONUP => PointerButton::Secondary,
                                _ => PointerButton::Middle,
                            };
                            if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
                                SetFocus(hwnd);
                                SetCapture(hwnd);
                                self.captured.set(GetCapture() == hwnd);
                                PointerInput::Down(sample, button)
                            } else {
                                if [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                                    .into_iter()
                                    .all(|key| !down(key))
                                    && self.captured.replace(false)
                                    && GetCapture() == hwnd
                                {
                                    ReleaseCapture();
                                }
                                PointerInput::Up(sample, button)
                            }
                        }
                    };
                    send(WindowEvent::Pointer(event));
                }
                WM_CHAR | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                    if let Some(event) = self.keyboard.borrow_mut().event(
                        msg,
                        wp as u16,
                        lp as u32,
                        modifiers(),
                        |code| {
                            char::from_u32(MapVirtualKeyW(code.into(), MAPVK_VK_TO_CHAR))
                                .filter(|c| !c.is_control())
                        },
                    ) {
                        send(WindowEvent::Key(event));
                    }
                    if matches!(msg, WM_SYSKEYDOWN | WM_SYSKEYUP) {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        Some(0)
    }
}

fn down(key: u16) -> bool {
    // SAFETY: Reads the calling thread's keyboard state without retaining data.
    unsafe { GetKeyState(key as i32) < 0 }
}

fn modifiers() -> Modifiers {
    Modifiers {
        shift: down(VK_SHIFT),
        control: down(VK_CONTROL),
        alt: down(VK_MENU),
        meta: down(VK_LWIN) || down(VK_RWIN),
    }
}

fn apply_cursor(cursor: Cursor) {
    let id = match cursor {
        Cursor::Pointer => IDC_HAND,
        Cursor::Text | Cursor::VerticalText => IDC_IBEAM,
        Cursor::Wait => IDC_WAIT,
        Cursor::Progress => IDC_APPSTARTING,
        Cursor::Help => IDC_HELP,
        Cursor::Crosshair | Cursor::Cell => IDC_CROSS,
        Cursor::NoDrop | Cursor::NotAllowed => IDC_NO,
        Cursor::ColResize | Cursor::EwResize => IDC_SIZEWE,
        Cursor::RowResize | Cursor::NsResize => IDC_SIZENS,
        Cursor::NwseResize => IDC_SIZENWSE,
        Cursor::NeswResize => IDC_SIZENESW,
        Cursor::Move | Cursor::Grab | Cursor::Grabbing | Cursor::AllScroll => IDC_SIZEALL,
        _ => IDC_ARROW,
    };
    // SAFETY: Shared system cursors are owned by Windows. Null hides the cursor.
    unsafe {
        SetCursor(if cursor == Cursor::None {
            null_mut()
        } else {
            LoadCursorW(null_mut(), id)
        });
    }
}
