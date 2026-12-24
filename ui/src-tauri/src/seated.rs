//! Opt-in taskbar perch. Observe public window rectangles; never modify Explorer.
use serde::Serialize;
use std::sync::Mutex;
use tauri::{Manager, PhysicalPosition, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::{
        FindWindowExW, GetClassNameW, GetForegroundWindow, GetWindowRect, IsWindowVisible,
    },
};

#[derive(Default)]
pub struct Perch(Mutex<Option<PhysicalPosition<i32>>>); // floating home only while perched

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum Status {
    Floating,
    Hidden,
    Seated { width: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Edge {
    Other,
    Hidden,
    Bottom { top: i32, depth: i32 },
}
type Bounds = [i32; 4];

fn edge([l, t, r, b]: Bounds, bar: Bounds, visible: bool) -> Edge {
    let [x, y, z, w] = bar;
    if r <= l || b <= t || z <= x || w <= y {
        return Edge::Other;
    }
    // Class may also refer to the shell on another display or a vertical/top taskbar.
    if z.min(r) - x.max(l) < (r - l) / 2
        || (z - x) < (w - y) * 2
        || y < t + (b - t) / 2
        || w < b - 2
        || y > b + 2
    {
        return Edge::Other;
    }
    let depth = b - y;
    if !visible || depth < 8 {
        Edge::Hidden
    } else {
        Edge::Bottom { top: y, depth }
    }
}

fn placement(
    m: Bounds,
    top: i32,
    depth: i32,
    scale: f64,
    home_x: i32,
    outer_width: i32,
) -> (PhysicalPosition<i32>, f64) {
    // Approved artwork is 144×192, with its sitting surface on row 138.
    // Keep feet on screen even on a compact taskbar. CSS draws this exact logical width.
    let width = (depth as f64 / scale * 144.0 / 54.0).clamp(1.0, 108.0);
    let offset = (width * 138.0 / 144.0 * scale).round() as i32;
    (
        PhysicalPosition::new(
            home_x.clamp(m[0], (m[2] - outer_width).max(m[0])),
            top - offset,
        ),
        width,
    )
}

fn bounds(hwnd: HWND) -> Option<Bounds> {
    let mut r = RECT::default();
    (!hwnd.is_null() && unsafe { GetWindowRect(hwnd, &mut r) } != 0)
        .then_some([r.left, r.top, r.right, r.bottom])
}

fn shell_edge(m: Bounds) -> Edge {
    for name in ["Shell_TrayWnd", "Shell_SecondaryTrayWnd"] {
        let class: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut last = std::ptr::null_mut();
        loop {
            let hwnd = unsafe {
                FindWindowExW(std::ptr::null_mut(), last, class.as_ptr(), std::ptr::null())
            };
            if hwnd.is_null() || hwnd == last {
                break;
            }
            last = hwnd;
            if let Some(rect) = bounds(hwnd) {
                let found = edge(m, rect, unsafe { IsWindowVisible(hwnd) } != 0);
                if found != Edge::Other {
                    return found;
                }
            }
        }
    }
    Edge::Other
}

fn fullscreen(m: Bounds, own: HWND) -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd == own
        || !bounds(hwnd)
            .is_some_and(|r| r[0] <= m[0] && r[1] <= m[1] && r[2] >= m[2] && r[3] >= m[3])
    {
        return false;
    }
    let mut name = [0u16; 96];
    let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) }.max(0) as usize;
    !matches!(
        String::from_utf16_lossy(&name[..len]).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

pub fn on_screen(window: &WebviewWindow, pos: PhysicalPosition<i32>) -> tauri::Result<bool> {
    Ok(window.available_monitors()?.iter().any(|m| {
        let p = m.position();
        let s = m.size();
        pos.x >= p.x
            && pos.y >= p.y
            && pos.x < p.x + s.width as i32
            && pos.y < p.y + s.height as i32
    }))
}

pub fn restore(window: &WebviewWindow) -> tauri::Result<()> {
    let state = window.state::<Perch>();
    let mut home = state.0.lock().unwrap();
    if let Some(pos) = *home {
        window.set_ignore_cursor_events(false)?;
        // A monitor may have disconnected while Vera was seated.
        if on_screen(window, pos)? {
            window.set_position(pos)?;
        } else if let Some(m) = window.primary_monitor()? {
            let area = m.work_area();
            let sz = window.outer_size()?;
            window.set_position(PhysicalPosition::new(
                area.position.x + (area.size.width.saturating_sub(sz.width + 16)) as i32,
                area.position.y + 16,
            ))?;
        }
        *home = None;
    }
    Ok(())
}

pub fn active(window: &WebviewWindow) -> bool {
    window.state::<Perch>().0.lock().unwrap().is_some()
}

pub fn update(window: &WebviewWindow) -> tauri::Result<Status> {
    let Some(m) = window.current_monitor()? else {
        restore(window)?;
        return Ok(Status::Floating);
    };
    let p = m.position();
    let s = m.size();
    let monitor = [p.x, p.y, p.x + s.width as i32, p.y + s.height as i32];
    let edge = shell_edge(monitor);
    if edge == Edge::Other {
        restore(window)?;
        return Ok(Status::Floating);
    }
    let state = window.state::<Perch>();
    let mut home = state.0.lock().unwrap();
    if home.is_none() {
        crate::widget::stop(window, true);
        let pos = window.outer_position()?;
        window.set_ignore_cursor_events(true)?;
        *home = Some(pos);
    }
    if let Edge::Bottom { top, depth } = edge {
        if !fullscreen(monitor, window.hwnd()?.0) {
            let (pos, width) = placement(
                monitor,
                top,
                depth,
                m.scale_factor(),
                home.unwrap().x,
                window.outer_size()?.width as i32,
            );
            if window.outer_position()? != pos {
                window.set_position(pos)?;
            }
            return Ok(Status::Seated { width });
        }
    }
    Ok(Status::Hidden)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anchors_real_bottom_only() {
        let m = [-1920, 0, 0, 1080];
        assert_eq!(
            edge(m, [-1920, 1020, 0, 1080], true),
            Edge::Bottom {
                top: 1020,
                depth: 60
            }
        );
        for r in [
            [0, 1020, 1920, 1080],
            [-1920, 0, -1870, 1080],
            [-1920, 0, 0, 48],
        ] {
            assert_eq!(edge(m, r, true), Edge::Other);
        }
        assert_eq!(edge(m, [-1920, 1078, 0, 1126], true), Edge::Hidden);
        assert_eq!(edge(m, [-1920, 1032, 0, 1080], false), Edge::Hidden);
    }
    #[test]
    fn seats_follow_dpi_and_short_taskbars() {
        for (scale, depth) in [(1.0, 48), (1.25, 60), (1.5, 72), (2.0, 48), (1.25, 30)] {
            let (p, w) = placement([-1920, 0, 0, 1080], 1080 - depth, depth, scale, 200, 140);
            assert_eq!(p.x, -140);
            assert_eq!(p.y + (w * 138. / 144. * scale).round() as i32, 1080 - depth);
            assert!(p.y + (w * 192. / 144. * scale).round() as i32 <= 1081);
        }
    }
}
