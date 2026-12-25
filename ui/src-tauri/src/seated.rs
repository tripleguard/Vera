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
pub struct Perch {
    home: Mutex<Option<PhysicalPosition<i32>>>,
    preview: Mutex<Option<Anchor>>,
    handle: Mutex<usize>,
}
mod drag;
pub fn hide_handle(window: &WebviewWindow) {
    drag::hide(window);
}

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
    drag::hide(window);
    let mut home = state.home.lock().unwrap();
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
    window.state::<Perch>().home.lock().unwrap().is_some()
}

// Device key of the Windows display + fraction along its usable rail. No absolute
// pixel position, machine/account name or desktop layout is written to the repo.
#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Anchor {
    display: u32,
    fraction: u16,
}

#[derive(Clone, Copy, Debug)]
struct Rail {
    display: u32,
    rect: Bounds,
    scale: f64,
    edge: Edge,
}

fn display_key(name: Option<&String>, origin: (i32, i32)) -> u32 {
    // Windows normally supplies a device path, not a mutable screen resolution.
    let fallback;
    let key = if let Some(name) = name.filter(|s| !s.is_empty()) {
        name.as_str()
    } else {
        fallback = format!("{},{}", origin.0, origin.1);
        &fallback
    };
    key.bytes().fold(2_166_136_261_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16_777_619)
    })
}
fn rail(m: &tauri::Monitor) -> Rail {
    let p = m.position();
    let s = m.size();
    let rect = [p.x, p.y, p.x + s.width as i32, p.y + s.height as i32];
    Rail {
        display: display_key(m.name(), (p.x, p.y)),
        rect,
        scale: m.scale_factor(),
        edge: shell_edge(rect),
    }
}
fn nearest(rails: &[Rail], x: i32, y: i32) -> Option<Rail> {
    rails
        .iter()
        .min_by_key(|r| {
            let [l, t, e, b] = r.rect;
            let dx = i64::from(x) - i64::from(x.clamp(l, e.saturating_sub(1).max(l)));
            let dy = i64::from(y) - i64::from(y.clamp(t, b.saturating_sub(1).max(t)));
            dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
        })
        .copied()
}
fn choose(rails: &[Rail], anchor: Option<Anchor>, primary: Option<u32>) -> Option<Rail> {
    anchor
        .and_then(|a| rails.iter().find(|r| r.display == a.display))
        .or_else(|| primary.and_then(|p| rails.iter().find(|r| r.display == p)))
        .or_else(|| rails.first())
        .copied()
}
fn span(r: Rail) -> i32 {
    (r.rect[2] - r.rect[0] - (crate::WIDGET_WIDTH * r.scale).round() as i32).max(0)
}
fn anchor_for(r: Rail, left: i32) -> Anchor {
    let span = span(r);
    let offset = (left - r.rect[0]).clamp(0, span);
    Anchor {
        display: r.display,
        fraction: ((i64::from(offset) * 10_000 + i64::from(span / 2)) / i64::from(span.max(1)))
            as u16,
    }
}
fn seat_x(r: Rail, a: Option<Anchor>) -> i32 {
    let span = span(r);
    let offset = a
        .filter(|a| a.display == r.display)
        .map(|a| ((i64::from(span) * i64::from(a.fraction.min(10_000)) + 5000) / 10_000) as i32)
        .unwrap_or_else(|| ((16. * r.scale).round() as i32).min(span));
    r.rect[0] + offset
}
fn place(
    window: &WebviewWindow,
    r: Rail,
    a: Option<Anchor>,
    top: i32,
    depth: i32,
) -> tauri::Result<f64> {
    let outer = (crate::WIDGET_WIDTH * r.scale).round() as i32;
    let (pos, width) = placement(r.rect, top, depth, r.scale, seat_x(r, a), outer);
    if window.outer_position()? != pos {
        window.set_position(pos)?;
    }
    drag::show(window, pos.x + outer / 2, pos.y, width * r.scale, top)?;
    Ok(width)
}

pub fn update(window: &WebviewWindow) -> tauri::Result<Status> {
    let anchor = window
        .state::<crate::Desktop>()
        .preferences
        .lock()
        .unwrap()
        .widget_seat_anchor;
    let preview = *window.state::<Perch>().preview.lock().unwrap();
    let anchor = preview.or(anchor);
    let monitors = window.available_monitors()?;
    // Only the chosen display needs a shell query outside an active drag.
    let primary = window
        .primary_monitor()?
        .map(|m| display_key(m.name(), (m.position().x, m.position().y)));
    let rails: Vec<_> = monitors
        .iter()
        .map(|m| {
            let p = m.position();
            let s = m.size();
            Rail {
                display: display_key(m.name(), (p.x, p.y)),
                rect: [p.x, p.y, p.x + s.width as i32, p.y + s.height as i32],
                scale: m.scale_factor(),
                edge: Edge::Other,
            }
        })
        .collect();
    let chosen = choose(&rails, anchor, primary);
    let Some(r) = chosen else {
        restore(window)?;
        return Ok(Status::Floating);
    };
    let edge = shell_edge(r.rect);
    if edge == Edge::Other {
        restore(window)?;
        return Ok(Status::Floating);
    }
    let state = window.state::<Perch>();
    {
        let mut home = state.home.lock().unwrap();
        if home.is_none() {
            crate::widget::stop(window, true);
            let pos = window.outer_position()?;
            window.set_ignore_cursor_events(true)?;
            *home = Some(pos);
        }
    }
    if let Edge::Bottom { top, depth } = edge {
        if !fullscreen(r.rect, window.hwnd()?.0) {
            return Ok(Status::Seated {
                width: place(window, r, anchor, top, depth)?,
            });
        }
    }
    drag::hide(window);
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
    #[test]
    fn drag_across_different_dpi_and_restore_after_display_changes() {
        let a = Rail {
            display: 1,
            rect: [0, 0, 1920, 1080],
            scale: 1.25,
            edge: Edge::Bottom {
                top: 1020,
                depth: 60,
            },
        };
        let mut b = Rail {
            display: 2,
            rect: [-2560, -400, 0, 1040],
            scale: 1.5,
            edge: Edge::Bottom {
                top: 968,
                depth: 72,
            },
        };
        assert_eq!(seat_x(a, None), 20);
        assert_eq!(nearest(&[a, b], -421, 900).unwrap().display, 2);
        let fraction = anchor_for(b, -1500);
        assert!((seat_x(b, Some(fraction)) + 1500).abs() <= 1);
        assert_eq!(choose(&[a, b], Some(fraction), Some(1)).unwrap().display, 2);
        // Missing monitor: primary, near the left, without rewriting the saved preference.
        assert_eq!(choose(&[a], Some(fraction), Some(1)).unwrap().display, 1);
        assert_eq!(seat_x(a, Some(fraction)), 20);
        // Same monitor, changed scale/resolution/location. Restore the relative point.
        b.rect = [1920, 0, 3840, 1080];
        b.scale = 1.;
        let left = seat_x(b, Some(fraction));
        assert!(left > 1920 && left < 3840);
        assert!((i32::from(anchor_for(b, left).fraction) - i32::from(fraction.fraction)).abs() < 5);
        assert_eq!(
            seat_x(b, Some(anchor_for(b, 99999))),
            3840 - crate::WIDGET_WIDTH as i32
        );
        assert_eq!(seat_x(b, Some(anchor_for(b, -3000))), 1920);
    }
}
