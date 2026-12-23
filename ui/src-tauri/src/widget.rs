use crate::{err, WIDGET};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager, PhysicalPosition, WebviewWindow};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{GetCursorPos, GetWindowRect, IsWindowVisible, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_MOVING, WM_NCDESTROY},
    },
};


const GAZE_STEPS: f64 = 16.0;

fn gaze_direction(x: f64, y: f64, width: f64) -> Option<[f64; 2]> {
    let radius = x.hypot(y);
    if width <= 0.0 || radius < width * 0.055 || radius > width * 1.65 {
        return None;
    }
    let step = std::f64::consts::TAU / GAZE_STEPS;
    let angle = (y.atan2(x) / step).round() * step;
    // Suppress tiny floating-point residuals in the cardinal directions.
    let round = |value: f64| (value * 1000.0).round() / 1000.0 + 0.0;
    Some([round(angle.cos()), round(angle.sin())])
}

pub fn pointer_gaze(window: &WebviewWindow) -> tauri::Result<Option<[f64; 2]>> {
    let hwnd = window.hwnd()?.0;
    let mut cursor = POINT::default();
    let mut bounds = RECT::default();
    // On the window thread: both calls use physical screen coordinates, including
    // negative origins on secondary monitors. No mouse hook, logging or capture.
    if unsafe { IsWindowVisible(hwnd) == 0 || GetWindowRect(hwnd, &mut bounds) == 0
        || GetCursorPos(&mut cursor) == 0 } {
        return Ok(None);
    }
    let width = f64::from(bounds.right - bounds.left);
    let height = f64::from(bounds.bottom - bounds.top);
    Ok(gaze_direction(
        f64::from(cursor.x - bounds.left) - width * 0.5,
        f64::from(cursor.y - bounds.top) - height * (60.0 / 176.0),
        width,
    ))
}

const DRAG_SUBCLASS: usize = 0x56455241;

struct Drag {
    window: WebviewWindow,
    last_x: Option<i32>,
    direction: &'static str,
}

pub fn observe_drag(window: &WebviewWindow) -> tauri::Result<()> {
    let hwnd = window.hwnd()?.0;
    let data = Box::into_raw(Box::new(Drag { window: window.clone(), last_x: None, direction: "still" }));
    // Installation and window messages share the window thread. WM_NCDESTROY owns final cleanup.
    if unsafe { SetWindowSubclass(hwnd, Some(drag_message), DRAG_SUBCLASS, data as usize) } == 0 {
        unsafe { drop(Box::from_raw(data)); }
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

unsafe extern "system" fn drag_message(
    hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, id: usize, data: usize,
) -> LRESULT {
    let drag = unsafe { &mut *(data as *mut Drag) };
    match message {
        WM_ENTERSIZEMOVE => {
            let mut bounds = RECT::default();
            drag.last_x = (unsafe { GetWindowRect(hwnd, &mut bounds) } != 0).then_some(bounds.left);
        }
        WM_MOVING if lparam != 0 && drag.last_x.is_some() => {
            // During WM_MOVING LPARAM points to the proposed screen rectangle.
            let x = unsafe { (*(lparam as *const RECT)).left };
            if let Some(previous) = drag.last_x.replace(x) {
                let direction = match x.cmp(&previous) {
                    std::cmp::Ordering::Less => "left",
                    std::cmp::Ordering::Greater => "right",
                    std::cmp::Ordering::Equal => drag.direction,
                };
                if direction != drag.direction {
                    drag.direction = direction;
                    let _ = drag.window.emit_to(WIDGET, "widget-drag-motion", direction);
                }
            }
        }
        WM_EXITSIZEMOVE => {
            drag.last_x = None;
            drag.direction = "still";
            let _ = drag.window.emit_to(WIDGET, "widget-drag-motion", "still");
        }
        WM_NCDESTROY => unsafe {
            RemoveWindowSubclass(hwnd, Some(drag_message), id);
            drop(Box::from_raw(data as *mut Drag));
        },
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[derive(Default)]
pub struct Motion(Mutex<Option<Excursion>>);

struct Excursion {
    started: Instant,
    home: PhysicalPosition<i32>,
    automatic: bool,
}

// All position changes and cancellations run on the window thread.
pub fn stop(window: &WebviewWindow, restore: bool) {
    let excursion = window.state::<Motion>().0.lock().unwrap().take();
    if let Some(excursion) = excursion.filter(|_| restore) {
        let _ = window.set_position(excursion.home);
    }
    let _ = window.emit_to(WIDGET, "widget-motion", "still");
}

pub fn cancel_roam(window: &WebviewWindow) {
    let roaming = window
        .state::<Motion>()
        .0
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|motion| motion.automatic);
    if roaming {
        stop(window, true);
    }
}

fn distance(x: i32, left: i32, right: i32, span: i32) -> i32 {
    if x < left || x > right {
        return 0;
    }
    if x - left >= right - x {
        -(x - left).min(span)
    } else {
        (right - x).min(span)
    }
}

pub fn run(window: &WebviewWindow, automatic: bool) -> Result<(), String> {
    if window.state::<Motion>().0.lock().unwrap().is_some() || !window.is_visible().map_err(err)? {
        return Ok(());
    }
    let Some(monitor) = window.current_monitor().map_err(err)? else {
        return Ok(());
    };
    let area = monitor.work_area();
    let home = window.outer_position().map_err(err)?;
    let width = window.outer_size().map_err(err)?.width;
    let dx = distance(
        home.x,
        area.position.x,
        area.position.x + area.size.width as i32 - width as i32,
        ((if automatic { 230.0 } else { 184.0 }) * monitor.scale_factor()).round() as i32,
    );
    let start = Instant::now();
    *window.state::<Motion>().0.lock().unwrap() = Some(Excursion {
        started: start,
        home,
        automatic,
    });
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        let mut previous = "";
        loop {
            let frame = window.clone();
            let (tx, rx) = tokio::sync::oneshot::channel();
            let scheduled = window.run_on_main_thread(move || {
                let motion = frame.state::<Motion>();
                if !motion
                    .0
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|active| active.started == start)
                {
                    return;
                }
                let t = start.elapsed().as_secs_f64();
                let (offset, phase) = if t < 0.96 {
                    (t / 0.96, if dx < 0 { "left" } else { "right" })
                } else if t < 1.60 {
                    (1.0, "jump")
                } else if t < 2.56 {
                    ((2.56 - t) / 0.96, if dx < 0 { "right" } else { "left" })
                } else {
                    (0.0, "still")
                };
                let x = home.x + (offset * f64::from(dx)).round() as i32;
                if frame
                    .set_position(PhysicalPosition::new(x, home.y))
                    .is_err()
                {
                    stop(&frame, true);
                    return;
                }
                if phase == "still" {
                    motion.0.lock().unwrap().take();
                }
                if phase != previous {
                    let _ = frame.emit_to(WIDGET, "widget-motion", phase);
                }
                let _ = tx.send(phase);
            });
            if scheduled.is_err() {
                break;
            }
            match rx.await {
                Err(_) | Ok("still") => break,
                Ok(phase) => previous = phase,
            }
            // One outstanding frame at most. No timer runs between excursions.
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaze_uses_equal_angles_and_a_local_radius() {
        assert_eq!(gaze_direction(0.0, 0.0, 112.0), None);
        assert_eq!(gaze_direction(250.0, 0.0, 112.0), None);
        assert_eq!(gaze_direction(0.0, -40.0, 112.0), Some([0.0, -1.0]));
        assert_eq!(gaze_direction(-40.0, 40.0, 112.0), Some([-0.707, 0.707]));
        assert_eq!(gaze_direction(80.0, 33.0, 112.0), Some([0.924, 0.383]));
        assert_eq!(gaze_direction(160.0, 66.0, 224.0), Some([0.924, 0.383]));
    }

    #[test]
    fn run_stays_on_current_monitor() {
        assert_eq!(distance(-132, -1920, -112, 184), -184);
        assert_eq!(distance(12, 0, 130, 184), 118);
        assert_eq!(distance(180, 0, 180, 276), -180);
        assert_eq!(distance(-20, 0, 180, 184), 0);
    }
}
