//! A tiny owned hit target over the face. The artwork window stays click-through:
//! not a single pixel over the Windows taskbar participates in hit testing.
//! No global mouse hooks, keyboard shortcuts, cursor warping or idle polling.
use super::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_LBUTTON,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

struct Grab {
    screens: Vec<Rail>,
    start: POINT,
    offset: f64,
    moved: bool,
    last: Option<Anchor>,
}
struct Mouse {
    window: WebviewWindow,
    grab: RefCell<Option<Grab>>,
}
const DRAG_TICK: usize = 0x5653;
const SUB: usize = 0x56534541;
const NAME: &[u16] = &[
    86, 101, 114, 97, 32, 83, 101, 97, 116, 32, 71, 114, 105, 112, 0,
]; // Vera Seat Grip
const STATIC: &[u16] = &[83, 84, 65, 84, 73, 67, 0];

fn handle(w: &WebviewWindow) -> tauri::Result<HWND> {
    let state = w.state::<Perch>();
    let old = *state.handle.lock().unwrap() as HWND;
    if !old.is_null() && unsafe { IsWindow(old) } != 0 {
        return Ok(old);
    }
    let h = unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            STATIC.as_ptr(),
            NAME.as_ptr(),
            WS_POPUP | 0x104,
            0,
            0,
            1,
            1,
            w.hwnd()?.0,
            null_mut(),
            null_mut(),
            null(),
        )
    }; // SS_NOTIFY | SS_BLACKRECT
    if h.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    let data = Box::into_raw(Box::new(Mouse {
        window: w.clone(),
        grab: RefCell::new(None),
    }));
    unsafe {
        // Nonzero alpha is required for Windows to deliver actual pointer input.
        if SetLayeredWindowAttributes(h, 0, 1, LWA_ALPHA) == 0
            || SetWindowSubclass(h, Some(message), SUB, data as usize) == 0
        {
            let error = std::io::Error::last_os_error();
            DestroyWindow(h);
            drop(Box::from_raw(data));
            return Err(error.into());
        }
    }
    *state.handle.lock().unwrap() = h as usize;
    Ok(h)
}
fn region(center: i32, top: i32, art: f64, bar_top: i32) -> Bounds {
    // Inside the head/torso silhouette at all gesture poses, never her legs.
    let half = (art * 0.15).round().max(1.) as i32;
    let y = top + (art * 0.36).round() as i32;
    [
        center - half,
        y,
        center + half,
        (top + (art * 0.85).round() as i32).min(bar_top),
    ]
}
pub(super) fn show(
    w: &WebviewWindow,
    center: i32,
    top: i32,
    art: f64,
    bar_top: i32,
) -> tauri::Result<()> {
    let h = handle(w)?;
    let r = region(center, top, art, bar_top);
    if r[3] <= r[1] {
        hide(w);
        return Ok(());
    }
    if bounds(h) != Some(r) || unsafe { IsWindowVisible(h) } == 0 {
        unsafe {
            SetWindowPos(
                h,
                HWND_TOPMOST,
                r[0],
                r[1],
                r[2] - r[0],
                r[3] - r[1],
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
    Ok(())
}
pub(super) fn hide(w: &WebviewWindow) {
    let state = w.state::<Perch>();
    let h = *state.handle.lock().unwrap() as HWND;
    if !h.is_null() {
        unsafe {
            if GetCapture() == h {
                ReleaseCapture();
            }
            KillTimer(h, DRAG_TICK);
            ShowWindow(h, SW_HIDE);
        }
    }
}
fn point(h: HWND, lp: LPARAM) -> Option<POINT> {
    let mut p = POINT {
        x: i32::from(lp as i16),
        y: i32::from((lp >> 16) as i16),
    };
    (unsafe { ClientToScreen(h, &mut p) } != 0).then_some(p)
}
fn begin(mouse: &Mouse, h: HWND, p: POINT) {
    let Some(rect) = mouse.window.hwnd().ok().and_then(|h| bounds(h.0)) else {
        return;
    };
    let Ok(screens) = mouse.window.available_monitors() else {
        return;
    };
    let screens: Vec<_> = screens.iter().map(rail).collect();
    let Some(r) = nearest(&screens, p.x, p.y) else {
        return;
    };
    *mouse.grab.borrow_mut() = Some(Grab {
        screens,
        start: p,
        offset: f64::from(p.x - rect[0]) / r.scale,
        moved: false,
        last: None,
    });
    unsafe {
        SetCapture(h);
        // A no-activate background popup can lose mouse-move notifications when a
        // fast pointer leaves it. Sample only during an actual held drag, never at rest.
        if GetAsyncKeyState(i32::from(VK_LBUTTON)) < 0 {
            SetTimer(h, DRAG_TICK, 24, None);
        }
    }
}
fn movement(mouse: &Mouse, p: POINT) {
    let change = {
        let mut cell = mouse.grab.borrow_mut();
        let Some(g) = cell.as_mut() else {
            return;
        };
        if !g.moved && (p.x - g.start.x).abs() + (p.y - g.start.y).abs() < 4 {
            return;
        }
        g.moved = true;
        let Some(r) = nearest(&g.screens, p.x, p.y) else {
            return;
        };
        let Edge::Bottom { top, depth } = r.edge else {
            return;
        };
        let a = anchor_for(r, p.x - (g.offset * r.scale).round() as i32);
        if g.last == Some(a) {
            return;
        }
        (a, r, top, depth)
    };
    let (a, r, top, depth) = change;
    if mouse.window.hwnd().is_ok_and(|w| fullscreen(r.rect, w.0)) {
        return;
    }
    if place(&mouse.window, r, Some(a), top, depth).is_ok() {
        *mouse.window.state::<Perch>().preview.lock().unwrap() = Some(a);
        if let Some(g) = mouse.grab.borrow_mut().as_mut() {
            g.last = Some(a);
        }
    }
}
fn finish(mouse: &Mouse, commit: bool) {
    let last = mouse.grab.borrow_mut().take().and_then(|g| g.last);
    *mouse.window.state::<Perch>().preview.lock().unwrap() = None;
    if let Some(anchor) = last.filter(|_| commit) {
        let state = mouse.window.state::<crate::Desktop>();
        let mut prefs = state.preferences.lock().unwrap();
        if prefs.widget_seated && prefs.widget_seat_anchor != Some(anchor) {
            let next = crate::Preferences {
                widget_seat_anchor: Some(anchor),
                ..*prefs
            };
            if next.save(&state.profile).is_ok() {
                *prefs = next;
            }
        }
    }
}
unsafe extern "system" fn message(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let m = unsafe { &*(data as *const Mouse) };
    match msg {
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_SETCURSOR => {
            unsafe {
                SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
            }
            return 1;
        }
        WM_LBUTTONDOWN => {
            if let Some(p) = point(h, lp) {
                begin(m, h, p);
            }
            return 0;
        }
        WM_MOUSEMOVE if unsafe { GetCapture() } == h => {
            if let Some(p) = point(h, lp) {
                movement(m, p);
            }
            return 0;
        }
        WM_TIMER if wp == DRAG_TICK => {
            let mut cursor = POINT::default();
            let valid = unsafe { GetCursorPos(&mut cursor) } != 0;
            if valid {
                movement(m, cursor);
            }
            if !valid || unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) } >= 0 {
                unsafe {
                    KillTimer(h, DRAG_TICK);
                }
                finish(m, valid);
                if unsafe { GetCapture() } == h {
                    unsafe {
                        ReleaseCapture();
                    }
                }
            }
            return 0;
        }
        WM_LBUTTONUP => {
            unsafe {
                KillTimer(h, DRAG_TICK);
            }
            if unsafe { GetCapture() } == h {
                if let Some(p) = point(h, lp) {
                    movement(m, p);
                }
                finish(m, true);
                unsafe {
                    ReleaseCapture();
                }
            }
            return 0;
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            unsafe {
                KillTimer(h, DRAG_TICK);
            }
            finish(m, false);
        }
        WM_NCDESTROY => {
            *m.window.state::<Perch>().handle.lock().unwrap() = 0;
            unsafe {
                RemoveWindowSubclass(h, Some(message), id);
                drop(Box::from_raw(data as *mut Mouse));
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(h, msg, wp, lp) }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hit_target_never_covers_taskbar() {
        for scale in [1., 1.25, 1.5, 2.] {
            for depth in [8, 30, 48, 80] {
                let (pos, width) =
                    placement([-1920, 0, 0, 1080], 1080 - depth, depth, scale, -200, 140);
                let r = region(-150, pos.y, width * scale, 1080 - depth);
                assert!(r[3] > r[1] && r[3] <= 1080 - depth);
            }
        }
    }
}
