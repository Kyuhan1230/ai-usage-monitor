pub fn uses_menu() -> bool {
    cfg!(windows) && !std::env::args().any(|arg| arg == "--plain-taskbar")
}

// The resting button occupies the existing physical tray slot. Extra pixels
// above it are clipped by the native window region until the menu opens.
#[cfg(any(windows, test))]
fn menu_bounds(
    slot: (i32, i32, u32, u32),
    scale: f64,
    desktop: (i32, i32, u32, u32),
) -> (i32, i32, u32, u32) {
    let (left, top, w, h) = desktop;
    // Reserve 104 logical pixels for the provider selector. The WebView
    // excludes it from the native hit region when only one tool is visible.
    let width = ((456.0 * scale).round() as u32).min(w);
    let extra = (394.0 * scale).round() as u32;
    let height = (extra + slot.3).min(h);
    let x = slot.0 + slot.2 as i32 - width as i32;
    let y = slot.1 - extra as i32;
    if y < top || x < left {
        // On a top taskbar there is no space to expand upwards.
        return (
            left + (w - width) as i32,
            top + (h - height) as i32,
            width,
            height,
        );
    }
    (x, y, width, height)
}

// Clip both painting and input. SetWindowRgn is called only when the
// footprint changes, never for the individual frames of the animation.
#[tauri::command]
pub fn set_taskbar_region(
    window: tauri::WebviewWindow,
    rects: Vec<[i32; 4]>,
) -> Result<(), String> {
    if window.label() != "taskbar-widget"
        || !uses_menu()
        || !(1..=2).contains(&rects.len())
        || rects.iter().any(|[x, y, right, bottom]| {
            *x < 0 || *y < 0 || x >= right || y >= bottom || *right > 8192 || *bottom > 8192
        })
    {
        return Err("Invalid taskbar region".into());
    }
    #[cfg(windows)]
    {
        use windows::Win32::Graphics::Gdi::{
            CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn,
        };
        let hwnd = window.hwnd().map_err(|error| error.to_string())?;
        // SAFETY: all handles are used locally. Windows owns the combined
        // region after a successful SetWindowRgn, otherwise we must free it.
        unsafe {
            let region = CreateRectRgn(0, 0, 0, 0);
            if region.0.is_null() {
                return Err("Could not allocate taskbar region".into());
            }
            for [x, y, right, bottom] in rects {
                let part = CreateRectRgn(x, y, right, bottom);
                if part.0.is_null() {
                    let _ = DeleteObject(region.into());
                    return Err("Could not allocate taskbar part".into());
                }
                let result = CombineRgn(Some(region), Some(region), Some(part), RGN_OR);
                let _ = DeleteObject(part.into());
                if result.0 == 0 {
                    let _ = DeleteObject(region.into());
                    return Err("Could not combine taskbar parts".into());
                }
            }
            if SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
                return Err("Could not apply taskbar region".into());
            }
        }
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn widget_width(hidden: &[String]) -> i32 {
    if ["codex", "claude"]
        .iter()
        .all(|provider| !hidden.iter().any(|name| name == provider))
    {
        216
    } else {
        116
    }
}

#[cfg(any(windows, test))]
fn widget_bounds(
    bar: (i32, i32, i32, i32),
    tray: (i32, i32, i32, i32),
    requested_width: i32,
) -> Option<(i32, i32, u32, u32)> {
    let height = bar.3 - bar.1;
    if !(24..=120).contains(&height) || bar.2 - bar.0 <= height || tray.0 - bar.0 < 120 {
        return None;
    }
    let widget_height = (height - 8).min(40);
    let width = requested_width.min(tray.0 - bar.0 - 4);
    Some((
        tray.0 - width - 4,
        bar.1 + (height - widget_height) / 2,
        width as u32,
        widget_height as u32,
    ))
}

#[cfg(any(windows, test))]
fn covers_taskbar(
    bar: (i32, i32, i32, i32),
    front: (i32, i32, i32, i32),
    class: &str,
    maximized: bool,
) -> bool {
    !maximized
        && !matches!(class, "Progman" | "WorkerW")
        && front.0 <= bar.0
        && front.1 <= bar.1
        && front.2 >= bar.2
        && front.3 >= bar.3
}

#[cfg(windows)]
fn restore_widget_position(
    widget: windows::Win32::Foundation::HWND,
    x: i32,
    y: i32,
) -> windows::core::Result<()> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };

    unsafe {
        let mut current = RECT::default();
        GetWindowRect(widget, &mut current)?;
        if (current.left, current.top) != (x, y) {
            SetWindowPos(
                widget,
                None,
                x,
                y,
                0,
                0,
                SWP_ASYNCWINDOWPOS | SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE,
            )?;
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn start(app: tauri::AppHandle) {
    use tauri::{Manager, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, FindWindowW, GW_HWNDPREV, GetClassNameW, GetForegroundWindow, GetWindow,
        GetWindowRect, HWND_TOPMOST, IsZoomed, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SetWindowPos,
    };
    use windows::core::{PCWSTR, w};

    std::thread::spawn(move || {
        let menu = uses_menu();
        let page = if menu {
            "taskbar-menu.html"
        } else {
            "taskbar.html"
        };
        let window =
            match WebviewWindowBuilder::new(&app, "taskbar-widget", WebviewUrl::App(page.into()))
                .title("AI usage")
                .inner_size(116.0, 40.0)
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .focused(false)
                .visible(false)
                .build()
            {
                Ok(window) => window,
                Err(error) => {
                    eprintln!("taskbar widget: {error}");
                    return;
                }
            };
        if !menu {
            let _ = window.set_ignore_cursor_events(true);
        }
        let mut shown = false;
        let mut last_bounds = None;
        loop {
            let bounds = unsafe {
                let shell = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok();
                shell.and_then(|shell| {
                    let tray =
                        FindWindowExW(Some(shell), None, w!("TrayNotifyWnd"), PCWSTR::null())
                            .ok()?;
                    let mut bar_rect = RECT::default();
                    let mut tray_rect = RECT::default();
                    GetWindowRect(shell, &mut bar_rect).ok()?;
                    GetWindowRect(tray, &mut tray_rect).ok()?;
                    let foreground = GetForegroundWindow();
                    let mut front_rect = RECT::default();
                    let mut class_name = [0u16; 256];
                    let class_length = GetClassNameW(foreground, &mut class_name).max(0) as usize;
                    let class = String::from_utf16_lossy(&class_name[..class_length]);
                    if foreground != shell
                        && GetWindowRect(foreground, &mut front_rect).is_ok()
                        && covers_taskbar(
                            (bar_rect.left, bar_rect.top, bar_rect.right, bar_rect.bottom),
                            (
                                front_rect.left,
                                front_rect.top,
                                front_rect.right,
                                front_rect.bottom,
                            ),
                            &class,
                            IsZoomed(foreground).as_bool(),
                        )
                    {
                        return None;
                    }
                    widget_bounds(
                        (bar_rect.left, bar_rect.top, bar_rect.right, bar_rect.bottom),
                        (
                            tray_rect.left,
                            tray_rect.top,
                            tray_rect.right,
                            tray_rect.bottom,
                        ),
                        if menu {
                            116
                        } else {
                            widget_width(&crate::hidden_providers())
                        },
                    )
                })
            };
            // A missing slot also means fullscreen. Never put a fallback
            // menu over a game or an Explorer restart.
            let bounds = if menu {
                bounds.and_then(|slot| {
                    let monitor = app.primary_monitor().ok().flatten()?;
                    let area = monitor.work_area();
                    Some(menu_bounds(
                        slot,
                        monitor.scale_factor(),
                        (
                            area.position.x,
                            area.position.y,
                            area.size.width,
                            area.size.height,
                        ),
                    ))
                })
            } else {
                bounds
            };
            if let Some((x, y, width, height)) = bounds {
                if last_bounds != Some((x, y, width, height)) {
                    let size = window.set_size(PhysicalSize::new(width, height));
                    if size.is_ok() {
                        last_bounds = Some((x, y, width, height));
                    }
                }
                // Windows can move the window while the taskbar bounds stay unchanged.
                if let Ok(widget) = window.hwnd() {
                    let _ = restore_widget_position(widget, x, y);
                }
                if !shown {
                    shown = window.show().is_ok();
                }
            } else if shown {
                let _ = window.hide();
                shown = false;
                last_bounds = None;
            }
            // Explorer may raise the taskbar at any time, even above a topmost
            // window. Restore the order promptly, but only when it is wrong.
            for _ in 0..4 {
                if shown && let Ok(widget) = window.hwnd() {
                    unsafe {
                        if let Ok(shell) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
                            let mut current = widget;
                            // A changing Z order can revisit a window. Keep
                            // this inexpensive even while Explorer restarts.
                            for _ in 0..256 {
                                let Ok(previous) = GetWindow(current, GW_HWNDPREV) else {
                                    break;
                                };
                                if previous == shell {
                                    let _ = SetWindowPos(
                                        widget,
                                        Some(HWND_TOPMOST),
                                        0,
                                        0,
                                        0,
                                        0,
                                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                                    );
                                    break;
                                }
                                if previous == current {
                                    break;
                                }
                                current = previous;
                            }
                        }
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            if app.get_webview_window("taskbar-widget").is_none() {
                break;
            }
        }
    });
}

#[cfg(not(windows))]
pub fn start(_app: tauri::AppHandle) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_stays_aligned_to_the_physical_slot_at_different_dpi() {
        let slot = (2178, 1396, 116, 40);
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let (x, y, width, height) = menu_bounds(slot, scale, (0, 0, 2560, 1392));
            assert_eq!(x + width as i32, slot.0 + slot.2 as i32);
            assert_eq!(y + height as i32, slot.1 + slot.3 as i32);
        }
        assert_eq!(
            menu_bounds((1200, 4, 116, 40), 1.0, (0, 48, 1920, 1032)),
            (1464, 646, 456, 434)
        );
    }

    #[cfg(windows)]
    #[test]
    fn restores_a_widget_moved_away_from_its_taskbar_position() {
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, GetWindowRect, MSG, PM_REMOVE,
            PeekMessageW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, TranslateMessage,
            WINDOW_EX_STYLE, WS_POPUP,
        };
        use windows::core::w;

        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                let _ = unsafe { DestroyWindow(self.0) };
            }
        }

        let widget = TestWindow(unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("taskbar position test"),
                WS_POPUP,
                100,
                200,
                116,
                40,
                None,
                None,
                None,
                None,
            )
            .expect("create hidden test window")
        });

        unsafe {
            SetWindowPos(
                widget.0,
                None,
                100,
                130,
                0,
                0,
                SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE,
            )
            .expect("move the window away from its target");
        }
        restore_widget_position(widget.0, 100, 200).expect("restore the window position");

        let mut rect = RECT::default();
        unsafe { GetWindowRect(widget.0, &mut rect) }.expect("read the window position");
        assert_eq!(
            (rect.left, rect.top, rect.right, rect.bottom),
            (100, 200, 216, 240)
        );

        unsafe {
            SetWindowPos(
                widget.0,
                None,
                120,
                130,
                0,
                0,
                SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE,
            )
            .expect("move the window a second time");
        }
        let handle = widget.0.0 as isize;
        let restored = std::thread::spawn(move || {
            restore_widget_position(HWND(handle as *mut _), 100, 200).is_ok()
        })
        .join()
        .expect("positioning thread did not panic");
        assert!(restored);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let mut message = MSG::default();
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                GetWindowRect(widget.0, &mut rect).expect("read the window position");
            }
            if (rect.left, rect.top) == (100, 200) || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            (rect.left, rect.top, rect.right, rect.bottom),
            (100, 200, 216, 240)
        );
    }

    #[test]
    fn places_readable_widget_immediately_before_the_notification_area() {
        assert_eq!(
            widget_bounds((0, 1392, 2560, 1440), (2298, 1392, 2560, 1440), 116),
            Some((2178, 1396, 116, 40))
        );
    }

    #[test]
    fn places_widget_inside_a_scaled_taskbar() {
        assert_eq!(
            widget_bounds((0, 2088, 3840, 2160), (3303, 2088, 3840, 2160), 216),
            Some((3083, 2104, 216, 40))
        );
    }

    #[test]
    fn skips_vertical_or_too_small_taskbars() {
        assert_eq!(
            widget_bounds((0, 0, 48, 1080), (0, 850, 48, 1080), 216),
            None
        );
        assert_eq!(widget_bounds((0, 0, 100, 48), (60, 0, 100, 48), 216), None);
    }

    #[test]
    fn widens_only_when_both_providers_are_visible() {
        assert_eq!(widget_width(&[]), 216);
        assert_eq!(widget_width(&["claude".into()]), 116);
        assert_eq!(widget_width(&["codex".into()]), 116);
        assert_eq!(widget_width(&["codex".into(), "claude".into()]), 116);
    }

    #[test]
    fn keeps_wide_widget_inside_a_narrow_taskbar() {
        assert_eq!(
            widget_bounds((0, 0, 240, 48), (180, 0, 240, 48), 216),
            Some((0, 4, 176, 40))
        );
    }

    #[test]
    fn hides_only_for_fullscreen_apps_not_desktop_or_maximized_windows() {
        let bar = (0, 1392, 2560, 1440);
        assert!(covers_taskbar(
            bar,
            (0, 0, 2560, 1440),
            "Chrome_WidgetWin_1",
            false
        ));
        assert!(!covers_taskbar(
            bar,
            (0, 0, 2560, 1392),
            "Chrome_WidgetWin_1",
            false
        ));
        assert!(!covers_taskbar(bar, (0, 0, 2560, 1440), "Progman", false));
        assert!(!covers_taskbar(bar, (0, 0, 2560, 1440), "WorkerW", false));
    }

    #[test]
    fn maximized_window_with_invisible_borders_is_not_fullscreen() {
        assert!(!covers_taskbar(
            (0, 1392, 2560, 1440),
            (-8, -8, 2568, 1448),
            "Chrome_WidgetWin_1",
            true
        ));
    }
}
