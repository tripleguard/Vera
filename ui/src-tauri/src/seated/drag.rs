//! A tiny owned hit target over the face. The artwork window stays click-through:
//! not a single pixel over the Windows taskbar participates in hit testing.
//! No global mouse hooks, keyboard shortcuts, cursor warping or idle polling.
use super::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{ClientToScreen, CreatePolygonRgn, DeleteObject, SetWindowRgn, WINDING},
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
    click_radius: f64,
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
    let px = |n: f64| (n * art / 144.).round() as i32;
    [
        center + px(37. - 72.),
        top + px(45.),
        center + px(105. - 72.) + 1,
        (top + px(136.) + 1).min(bar_top),
    ]
}
// An inset contour from the common opaque head and torso of the approved
// 144x192 seated cells. Never capture the taskbar, the notes, or the padding.
const SILHOUETTE: [(i32, i32); 17] = [
    (63, 45),
    (82, 45),
    (96, 57),
    (104, 74),
    (105, 89),
    (96, 95),
    (83, 103),
    (84, 124),
    (94, 136),
    (49, 136),
    (62, 123),
    (64, 113),
    (63, 103),
    (45, 96),
    (37, 89),
    (39, 71),
    (45, 58),
];
fn shape(h: HWND, r: Bounds, center: i32, top: i32, art: f64) -> tauri::Result<()> {
    let points = SILHOUETTE.map(|(x, y)| POINT {
        x: center + (f64::from(x - 72) * art / 144.).round() as i32 - r[0],
        y: top + (f64::from(y) * art / 144.).round() as i32 - r[1],
    });
    let region = unsafe { CreatePolygonRgn(points.as_ptr(), points.len() as i32, WINDING) };
    if region.is_null() {
        return Err(std::io::Error::last_os_error().into());
    }
    if unsafe { SetWindowRgn(h, region, 0) } == 0 {
        let error = std::io::Error::last_os_error();
        unsafe {
            DeleteObject(region);
        }
        return Err(error.into());
    }
    // Windows owns the region after SetWindowRgn succeeds.
    Ok(())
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
    let old = bounds(h);
    if !old.is_some_and(|b| b[2] - b[0] == r[2] - r[0] && b[3] - b[1] == r[3] - r[1]) {
        shape(h, r, center, top, art)?;
    }
    if old != Some(r) || unsafe { IsWindowVisible(h) } == 0 {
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
        click_radius: 5.0 * r.scale,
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
        if !g.moved
            && (f64::from(p.x) - f64::from(g.start.x)).hypot(f64::from(p.y) - f64::from(g.start.y))
                < g.click_radius
        {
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
fn finish(mouse: &Mouse, commit: bool) -> bool {
    let grab = mouse.grab.borrow_mut().take();
    let click = commit && grab.as_ref().is_some_and(|g| !g.moved);
    let last = grab.and_then(|g| g.last);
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
    click
}
fn release(mouse: &Mouse, h: HWND, p: Option<POINT>) {
    unsafe {
        KillTimer(h, DRAG_TICK);
    }
    if unsafe { GetCapture() } != h {
        return;
    }
    if let Some(p) = p {
        movement(mouse, p);
    }
    let click = finish(mouse, p.is_some());
    unsafe {
        ReleaseCapture();
    }
    // Even a small release outside the silhouette is not a click. Check only
    // on click, never poll or move the real cursor.
    if click && p.is_some_and(|p| unsafe { WindowFromPoint(p) } == h) {
        let _ = crate::toggle_chat(mouse.window.app_handle());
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
            if !valid || unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) } >= 0 {
                release(m, h, valid.then_some(cursor));
            } else {
                movement(m, cursor);
            }
            return 0;
        }
        WM_LBUTTONUP => {
            release(m, h, point(h, lp));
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
    fn click_contour_tracks_head_and_body_not_transparent_pixels() {
        use windows_sys::Win32::Graphics::Gdi::PtInRegion;
        let points = SILHOUETTE.map(|(x, y)| POINT { x, y });
        let mask = unsafe { CreatePolygonRgn(points.as_ptr(), points.len() as i32, WINDING) };
        assert!(!mask.is_null());
        let inside = |x, y| unsafe { PtInRegion(mask, x, y) != 0 };
        assert!(inside(53, 78) && inside(93, 82) && inside(72, 131));
        assert!(!inside(45, 122) && !inside(72, 140));
        let atlas = image::load_from_memory(include_bytes!(
            "../../../src/assets/vera-mini-seated-poses.webp"
        ))
        .unwrap()
        .into_rgba8();
        let mut transparent = 0;
        for y in 44..138 {
            for x in 34..107 {
                if inside(x, y) {
                    for cell in 0..21 {
                        transparent += usize::from(
                            atlas.get_pixel(
                                (cell % 5) * 144 + x as u32,
                                (cell / 5) * 192 + y as u32,
                            )[3] < 48,
                        );
                    }
                }
            }
        }
        unsafe {
            DeleteObject(mask);
        }
        assert_eq!(
            transparent, 0,
            "grip must stay inside the seated character in every idle cell"
        );
    }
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
