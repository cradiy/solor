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
use windows::Win32::System::SystemServices::{
    MK_CONTROL, MK_LBUTTON, MK_MBUTTON, MK_RBUTTON, MK_SHIFT, MK_XBUTTON1, MK_XBUTTON2,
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
const BUTTONS: u32 = MK_LBUTTON.0 | MK_RBUTTON.0 | MK_MBUTTON.0 | MK_XBUTTON1.0 | MK_XBUTTON2.0;

#[derive(Default)]
pub(super) struct Input {
    tracking: Cell<Option<u32>>,
    captured: Cell<bool>,
    cursor: Cell<Option<Cursor>>,
    wheel_step: Cell<Option<ScrollDelta>>,
    keyboard: RefCell<crate::keyboard::Keyboard>,
}

fn wheel_step(hwnd: HWND) -> ScrollDelta {
    fn units(action: SYSTEM_PARAMETERS_INFO_ACTION) -> u32 {
        let mut value = 0u32;
        // SAFETY: Both wheel queries write one UINT and retain no pointer.
        if unsafe { SystemParametersInfoW(action, 0, (&raw mut value).cast(), 0) } == 0 {
            return 3;
        }
        value
    }

    let mut client = RECT::default();
    // SAFETY: The window procedure owns this live HWND and the output rectangle.
    let scale = unsafe {
        if GetClientRect(hwnd, &mut client) == 0 {
            return ScrollDelta::default();
        }
        GetDpiForWindow(hwnd) as f32 / 96.
    };
    // A step cannot exceed a page, including the WHEEL_PAGESCROLL sentinel.
    let step = |count: u32, extent: i32| px((count as f32 * 16.).min(extent as f32 / scale));
    ScrollDelta {
        x: step(units(SPI_GETWHEELSCROLLCHARS), client.right),
        y: step(units(SPI_GETWHEELSCROLLLINES), client.bottom),
    }
}

impl Input {
    pub(super) fn invalidate_wheel_step(&self) {
        self.wheel_step.set(None);
    }

    pub(super) fn cursor(&self, cursor: Cursor) {
        if self.cursor.replace(Some(cursor)) != Some(cursor)
            && self.tracking.get() == Some(TME_LEAVE)
        {
            apply_cursor(cursor);
        }
    }

    pub(super) fn position(hwnd: HWND, lp: LPARAM, screen: bool) -> Option<Origin> {
        let mut at = POINT {
            x: lp as i16 as i32,
            y: (lp >> 16) as i16 as i32,
        };
        // SAFETY: The window procedure owns this HWND and the stack point.
        if screen && unsafe { ScreenToClient(hwnd, &mut at) } == 0 {
            return None;
        }
        let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.;
        Some(Origin {
            x: px(at.x as f32 / scale),
            y: px(at.y as f32 / scale),
        })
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
            // Client handlers can still capture the press before a native drag.
            let caption = matches!(wp as u32, HTMAXBUTTON | HTCAPTION);
            let client_msg = match msg {
                WM_NCMOUSEMOVE if caption => WM_MOUSEMOVE,
                WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if caption => WM_LBUTTONDOWN,
                WM_NCMBUTTONDOWN | WM_NCMBUTTONDBLCLK if caption => WM_MBUTTONDOWN,
                _ => msg,
            };
            let nc = client_msg != msg;
            let msg = client_msg;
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
                // Moving from the maximize button to a resize edge stays
                // within the non-client area, so Windows sends no leave.
                WM_MOUSELEAVE | WM_NCMOUSELEAVE | WM_NCMOUSEMOVE => {
                    let flags = if msg == WM_MOUSELEAVE {
                        TME_LEAVE
                    } else {
                        TME_LEAVE | TME_NONCLIENT
                    };
                    if self.tracking.get() != Some(flags) {
                        return None;
                    }
                    self.tracking.set(None);
                    send(WindowEvent::Pointer(PointerInput::Leave(MOUSE)));
                    return None;
                }
                WM_CAPTURECHANGED => {
                    if self.captured.replace(false) {
                        send(WindowEvent::Pointer(PointerInput::Cancel(MOUSE)));
                    }
                }
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
                | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL => {
                    let screen = nc || matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL);
                    let sample = PointerSample {
                        id: MOUSE,
                        kind: PointerKind::Mouse,
                        modifiers: modifiers((!nc).then_some(wp as u32)),
                        position: Self::position(hwnd, lp, screen)?,
                    };
                    let event = match msg {
                        WM_MOUSEMOVE => {
                            let flags = if nc {
                                TME_LEAVE | TME_NONCLIENT
                            } else {
                                TME_LEAVE
                            };
                            if self.tracking.get() != Some(flags) {
                                let mut track = TRACKMOUSEEVENT {
                                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                    dwFlags: flags,
                                    hwndTrack: hwnd,
                                    dwHoverTime: 0,
                                };
                                self.tracking
                                    .set((TrackMouseEvent(&mut track) != 0).then_some(flags));
                            }
                            PointerInput::Move(sample)
                        }
                        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                            let step = self.wheel_step.get().unwrap_or_else(|| {
                                let step = wheel_step(hwnd);
                                self.wheel_step.set(Some(step));
                                step
                            });
                            let change = (wp >> 16) as i16 as f32 / WHEEL_DELTA as f32;
                            let mut delta = ScrollDelta::default();
                            if msg == WM_MOUSEHWHEEL {
                                delta.x = step.x * change;
                            } else if sample.modifiers.shift {
                                delta.x = step.x * -change;
                            } else {
                                delta.y = step.y * -change;
                            }
                            if delta == ScrollDelta::default() {
                                return Some(0);
                            }
                            PointerInput::Scroll(sample, delta)
                        }
                        _ => {
                            let button = match msg {
                                WM_LBUTTONDOWN | WM_LBUTTONUP => PointerButton::Primary,
                                WM_RBUTTONDOWN | WM_RBUTTONUP => PointerButton::Secondary,
                                WM_XBUTTONDOWN | WM_XBUTTONUP => match (wp >> 16) as u16 {
                                    XBUTTON1 => PointerButton::Other(3),
                                    XBUTTON2 => PointerButton::Other(4),
                                    _ => return None,
                                },
                                _ => PointerButton::Middle,
                            };
                            if matches!(
                                msg,
                                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
                            ) {
                                // Recapturing the same HWND can cancel the first button's press.
                                if !self.captured.get() {
                                    SetFocus(hwnd);
                                    SetCapture(hwnd);
                                    self.captured.set(GetCapture() == hwnd);
                                }
                                PointerInput::Down(sample, button)
                            } else {
                                if wp as u32 & BUTTONS == 0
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
                    if matches!(msg, WM_XBUTTONDOWN | WM_XBUTTONUP) {
                        return Some(1);
                    }
                    if nc && msg == WM_MOUSEMOVE {
                        return None;
                    }
                }
                WM_CHAR | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                    if let Some(event) = self.keyboard.borrow_mut().event(
                        msg,
                        wp as u16,
                        lp as u32,
                        modifiers(None),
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

fn modifiers(mouse_flags: Option<u32>) -> Modifiers {
    let (shift, control) = match mouse_flags {
        Some(flags) => (flags & MK_SHIFT.0 != 0, flags & MK_CONTROL.0 != 0),
        None => (down(VK_SHIFT), down(VK_CONTROL)),
    };
    Modifiers {
        shift,
        control,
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
        Cursor::Resize(edge) => match edge {
            solor::ResizeEdge::Left | solor::ResizeEdge::Right => IDC_SIZEWE,
            solor::ResizeEdge::Top | solor::ResizeEdge::Bottom => IDC_SIZENS,
            solor::ResizeEdge::TopLeft | solor::ResizeEdge::BottomRight => IDC_SIZENWSE,
            solor::ResizeEdge::TopRight | solor::ResizeEdge::BottomLeft => IDC_SIZENESW,
        },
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
