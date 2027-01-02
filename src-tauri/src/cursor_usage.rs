//! Read the two Plan & Usage bars, or the active pool in the chat toolbar.
//! No input injection, screenshots, credentials, account IDs or editor content.
use serde_json::Value;

#[cfg(any(windows, test))]
fn usage_left(label: &str) -> Option<u8> {
    let n = label
        .trim()
        .strip_prefix("Usage ")?
        .trim()
        .strip_suffix('%')?;
    if n.is_empty() || n.len() > 3 || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    100_u8.checked_sub(n.parse().ok()?)
}

// Only classify a model selector in the toolbar paired with Usage. In
// particular, never infer the pool from a percentage or the Context meter.
#[cfg(any(windows, test))]
fn model_pool(name: &str) -> Option<(&'static str, &'static str)> {
    let name = name.trim_matches(|c: char| c.is_whitespace() || c == '\u{200b}');
    let model = name.split_whitespace().next()?.to_ascii_lowercase();
    if model
        .strip_prefix("gpt-")
        .is_some_and(|suffix| suffix.starts_with(|c: char| c.is_ascii_digit()))
    {
        return Some(("cursor_other", "Other Models"));
    }
    match model.as_str() {
        "grok" | "composer" | "auto" => Some(("cursor_native", "SpaceX Models")),
        "claude" | "opus" | "sonnet" | "haiku" | "gemini" | "deepseek" | "gpt" => {
            Some(("cursor_other", "Other Models"))
        }
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn remaining(value: f64, min: f64, max: f64) -> Option<u8> {
    if min != 0.0 || !matches!(max, 1.0 | 100.0) || !(min..=max).contains(&value) {
        return None;
    }
    Some((100.0 - 100.0 * value / max).round() as u8)
}

#[cfg(any(windows, test))]
fn reset_label(name: &str) -> Option<String> {
    // The UI only gives a day. Do not synthesize a time, timezone or countdown.
    let (month, day) = name.trim().split_once(' ')?;
    let m = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|s| s.eq_ignore_ascii_case(month))?
        + 1;
    let d = day.trim().parse::<u32>().ok()?;
    time::Date::from_calendar_date(
        2000,
        time::Month::try_from(m as u8).ok()?,
        d.try_into().ok()?,
    )
    .ok()?;
    Some(format!("{m:02}/{d:02}"))
}

#[cfg(windows)]
mod desktop {
    use super::*;
    use serde_json::json;
    use windows::Win32::Foundation::{CloseHandle, HWND};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement,
        IUIAutomationRangeValuePattern, PropertyConditionFlags_MatchSubstring, TreeScope_Children,
        TreeScope_Descendants, UIA_ButtonControlTypeId, UIA_ControlTypePropertyId,
        UIA_GroupControlTypeId, UIA_NamePropertyId, UIA_ProgressBarControlTypeId,
        UIA_RangeValuePatternId, UIA_TextControlTypeId, UIA_ToolBarControlTypeId,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, IsWindowVisible,
    };
    use windows::core::{Interface, PCWSTR, PWSTR, w};

    fn is_cursor(hwnd: HWND) -> bool {
        // SAFETY: Windows fills a bounded path buffer. The query-only handle
        // is closed on both success and failure before examining the name.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut path = [0u16; 512];
            let mut len = path.len() as u32;
            let result = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut len,
            );
            let _ = CloseHandle(process);
            result.is_ok()
                && String::from_utf16_lossy(&path[..len as usize])
                    .rsplit('\\')
                    .next()
                    .is_some_and(|name| name.eq_ignore_ascii_case("Cursor.exe"))
        }
    }

    fn field(
        ui: &IUIAutomation,
        root: &IUIAutomationElement,
        control: i32,
        label: &str,
    ) -> Option<IUIAutomationElement> {
        // SAFETY: All interfaces stay on this COM thread. Restrict matches
        // by name and role inside this single application's window.
        unsafe {
            let name = ui
                .CreatePropertyCondition(UIA_NamePropertyId, &label.into())
                .ok()?;
            let role = ui
                .CreatePropertyCondition(UIA_ControlTypePropertyId, &control.into())
                .ok()?;
            let filter = ui.CreateAndCondition(&name, &role).ok()?;
            root.FindFirst(TreeScope_Descendants, &filter).ok()
        }
    }

    fn toolbar_pool(
        ui: &IUIAutomation,
        usage: &IUIAutomationElement,
    ) -> Option<(&'static str, &'static str)> {
        // SAFETY: all the walker and element calls run on this COM thread.
        // Only the nearby editor toolbar is relevant. Never follow the
        // editor's text field or read the chat transcript.
        unsafe {
            let walker = ui.ControlViewWalker().ok()?;
            let toolbar = ui
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &UIA_ToolBarControlTypeId.0.into(),
                )
                .ok()?;
            let button = ui
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &UIA_ButtonControlTypeId.0.into(),
                )
                .ok()?;
            let mut sibling = usage.clone();
            for _ in 0..4 {
                sibling = walker.GetPreviousSiblingElement(&sibling).ok()?;
                let ty = sibling.CurrentControlType().ok()?;
                let bar = if ty == UIA_ToolBarControlTypeId {
                    sibling.clone()
                } else if ty == UIA_GroupControlTypeId {
                    sibling.FindFirst(TreeScope_Descendants, &toolbar).ok()?
                } else {
                    continue;
                };
                let buttons = bar.FindAll(TreeScope_Children, &button).ok()?;
                let mut matched = None;
                for i in 0..buttons.Length().ok()?.min(12) {
                    let name = buttons.GetElement(i).ok()?.CurrentName().ok()?;
                    if let Some(pool) = model_pool(&name.to_string())
                        && matched.replace(pool).is_some()
                    {
                        return None;
                    }
                }
                return matched;
            }
            None
        }
    }

    fn chat_usage(ui: &IUIAutomation, root: &IUIAutomationElement) -> Option<Value> {
        // SAFETY: restrict the query to accessible buttons, then require
        // the exact Usage label, its toolbar and an unambiguous model.
        unsafe {
            let button = ui
                .CreatePropertyCondition(
                    UIA_ControlTypePropertyId,
                    &UIA_ButtonControlTypeId.0.into(),
                )
                .ok()?;
            let usage = ui
                .CreatePropertyConditionEx(
                    UIA_NamePropertyId,
                    &"Usage ".into(),
                    PropertyConditionFlags_MatchSubstring,
                )
                .ok()?;
            let filter = ui.CreateAndCondition(&button, &usage).ok()?;
            let matches = root.FindAll(TreeScope_Descendants, &filter).ok()?;
            let mut result = None;
            for i in 0..matches.Length().ok()? {
                let control = matches.GetElement(i).ok()?;
                let label = control.CurrentName().ok()?;
                let Some(left) = usage_left(&label.to_string()) else {
                    continue;
                };
                let (kind, name) = toolbar_pool(ui, &control)?;
                // A model switch can replace the readout during the scan.
                if result.is_some() || control.CurrentName().ok()? != label {
                    return None;
                }
                result = Some(
                    json!({"source":"chat","pools":[{"kind":kind, "name":name, "remaining":left}]}),
                );
            }
            result
        }
    }

    fn read_window(ui: &IUIAutomation, hwnd: HWND) -> Option<Value> {
        // SAFETY: UIA calls are read-only. A disappearing view or an
        // unsupported role is treated as unavailable, never as zero.
        unsafe {
            let root = ui.ElementFromHandle(hwnd).ok()?;
            let text = |name: &str| field(ui, &root, UIA_TextControlTypeId.0, name);
            // The text node can retain the space before its adjacent date.
            let Some(reset) =
                text("Usage limits reset on ").or_else(|| text("Usage limits reset on"))
            else {
                return chat_usage(ui, &root);
            };
            if field(ui, &root, UIA_ProgressBarControlTypeId.0, "Loading usage").is_some() {
                return None;
            }
            text("% used")?;
            let date = ui
                .ControlViewWalker()
                .ok()
                .and_then(|walker| walker.GetNextSiblingElement(&reset).ok())
                .and_then(|el| el.CurrentName().ok())
                .and_then(|name| reset_label(&name.to_string()));
            let mut pools = Vec::new();
            for (kind, names) in [
                (
                    "cursor_native",
                    &["SpaceX Models", "Cursor Models", "Auto + Composer"][..],
                ),
                ("cursor_other", &["Other Models", "API Models"][..]),
            ] {
                for name in names {
                    let Some(bar) = field(ui, &root, UIA_ProgressBarControlTypeId.0, name) else {
                        continue;
                    };
                    let range: IUIAutomationRangeValuePattern =
                        bar.GetCurrentPatternAs(UIA_RangeValuePatternId).ok()?;
                    let left = remaining(
                        range.CurrentValue().ok()?,
                        range.CurrentMinimum().ok()?,
                        range.CurrentMaximum().ok()?,
                    )?;
                    pools.push(json!({"kind":kind, "name":name, "remaining":left}));
                    break;
                }
            }
            (!pools.is_empty()).then(|| json!({"pools":pools, "reset":date}))
        }
    }

    fn scan() -> Option<Value> {
        // SAFETY: Enumerate top-level Chromium windows without activating any.
        // Construct UI Automation only after identifying a Cursor process.
        unsafe {
            let mut previous = None;
            let mut matches = None;
            for _ in 0..256 {
                let Ok(hwnd) =
                    FindWindowExW(None, previous, w!("Chrome_WidgetWin_1"), PCWSTR::null())
                else {
                    break;
                };
                if previous == Some(hwnd) {
                    break;
                }
                previous = Some(hwnd);
                if !IsWindowVisible(hwnd).as_bool() || !is_cursor(hwnd) {
                    continue;
                }
                let ui: IUIAutomation =
                    CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
                let timed = ui.cast::<IUIAutomation2>().ok()?;
                timed.SetConnectionTimeout(1200).ok()?;
                timed.SetTransactionTimeout(1200).ok()?;
                if let Some(value) = read_window(&ui, hwnd) {
                    if matches.as_ref().is_some_and(|old| old != &value) {
                        return None; // Ambiguous accounts across windows.
                    }
                    matches = Some(value);
                }
            }
            matches
        }
    }

    pub(super) fn read() -> Option<Value> {
        // SAFETY: Balance every successful COM init on the worker thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let value = scan();
            CoUninitialize();
            value
        }
    }
}

#[tauri::command]
pub async fn cursor_limits(window: tauri::WebviewWindow) -> Result<Option<Value>, String> {
    if window.label() != "taskbar-widget" {
        return Err("Unsupported window".into());
    }
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(desktop::read)
            .await
            .map_err(|error| error.to_string())
    }
    #[cfg(not(windows))]
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_quota_must_not_come_from_context_or_unrelated_buttons() {
        assert_eq!(usage_left("Usage 86%"), Some(14));
        assert_eq!(usage_left("Usage 100%"), Some(0));
        assert_eq!(usage_left("Usage 0%"), Some(100));
        for invalid in [
            "Context 12%",
            "Usage 101%",
            "Usage 3.4%",
            "Usage 86% used",
            "Usage +2%",
            "Usage",
        ] {
            assert_eq!(usage_left(invalid), None);
        }
        for own in ["Grok 4.7 High Fast\u{200b}", "Composer 2", "Auto"] {
            assert_eq!(model_pool(own).unwrap().0, "cursor_native");
        }
        for other in ["Claude Opus 5.6 High", "GPT-6.2 Sol", "Gemini 3"] {
            assert_eq!(model_pool(other).unwrap().0, "cursor_other");
        }
        for unknown in ["", "New Chat", "Automate", "GPT-settings", "Custom"] {
            assert_eq!(model_pool(unknown), None);
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires a Cursor chat with Usage Summary enabled and settings closed"]
    fn visible_cursor_chat_quota() {
        let reading = desktop::read().expect("No supported Cursor chat toolbar");
        assert_eq!(reading["source"], "chat");
        assert_eq!(reading["pools"].as_array().unwrap().len(), 1);
        assert!(
            reading["pools"][0]["remaining"]
                .as_u64()
                .is_some_and(|n| n <= 100)
        );
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires Cursor's Plan & Usage panel to be open"]
    fn visible_cursor_quotas() {
        let reading = desktop::read().expect("No supported Cursor usage panel");
        assert!(reading["pools"].as_array().is_some_and(|p| !p.is_empty()));
        assert!(reading["reset"].is_string());
    }

    #[test]
    fn cursor_uses_plan_percent_and_supports_both_scales() {
        assert_eq!(remaining(85.0, 0.0, 100.0), Some(15));
        assert_eq!(remaining(1.0, 0.0, 1.0), Some(0));
        assert_eq!(remaining(0.0, 0.0, 100.0), Some(100));
        assert_eq!(remaining(0.85, 0.0, 1.0), Some(15));
        assert_eq!(remaining(f64::NAN, 0.0, 1.0), None);
        assert_eq!(remaining(101.0, 0.0, 100.0), None);
        assert_eq!(remaining(100.0, 0.0, 500.0), None);
    }

    #[test]
    fn cursor_reset_is_a_date_without_an_invented_time() {
        assert_eq!(reset_label("Jan 13").as_deref(), Some("01/13"));
        assert_eq!(reset_label("May 1").as_deref(), Some("05/01"));
        assert_eq!(reset_label("Feb 31"), None);
        assert_eq!(reset_label("unknown"), None);
    }
}
