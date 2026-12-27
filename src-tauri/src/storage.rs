use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(std::env::home_dir)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| std::process::exit(1))
}

pub fn data_dir() -> PathBuf {
    #[cfg(feature = "updater-e2e")]
    {
        std::env::temp_dir().join("codex-claude-usage-updater-e2e")
    }
    #[cfg(not(feature = "updater-e2e"))]
    {
        home_dir().join(".codex-usage-wrapper")
    }
}

pub fn now_kst_iso() -> String {
    crate::datetime::iso(time::OffsetDateTime::now_utc().to_offset(crate::datetime::KST))
}

fn is_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

pub fn read_bounded(path: &Path, maximum: u64) -> Option<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || is_reparse(&metadata) || metadata.len() > maximum {
        return None;
    }
    let mut data = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(maximum + 1)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() as u64 <= maximum).then_some(data)
}

pub fn read_json(path: &Path) -> Option<Value> {
    let data = read_bounded(path, 8 * 1024 * 1024)?;
    let body = std::str::from_utf8(&data).ok()?;
    serde_json::from_str(body.trim_start_matches('\u{feff}')).ok()
}

pub fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let mut body = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    body.push(b'\n');
    replace_file(path, &body)
}

// 각 창과 statusLine이 동시에 저장해도 읽는 쪽에는 완성된 파일만 보인다.
pub fn replace_file(path: &Path, body: &[u8]) -> Result<(), String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let temporary = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    let result = file.write_all(body);
    drop(file);
    if let Err(error) = result.and_then(|_| fs::rename(&temporary, path)) {
        let _ = fs::remove_file(&temporary);
        return Err(error.to_string());
    }
    Ok(())
}

// Serialize the independent Claude statusLine process with foreground CLI completions.
// The OS releases the lock on process exit. A stuck writer never blocks UI reads.
pub fn lock_status(path: &Path) -> Result<fs::File, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))
        .map_err(|e| e.to_string())?;
    for _ in 0..50 {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            Err(fs::TryLockError::Error(e)) => return Err(e.to_string()),
        }
    }
    Err("사용량 기록이 사용 중입니다.".into())
}

pub fn append_history(history_dir: &Path, status: &Value) -> Result<(), String> {
    fs::create_dir_all(history_dir).map_err(|error| error.to_string())?;
    let date = status
        .get("captured_at")
        .and_then(Value::as_str)
        .and_then(crate::datetime::parse)
        .map(|time| time.date().to_string())
        .ok_or("기록 일자가 올바르지 않습니다.")?;
    let path = history_dir.join(format!("{date}.jsonl"));
    if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
        return Err("기록 파일을 확인해 주세요.".into());
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| error.to_string())?;
    let mut record = serde_json::to_vec(status).map_err(|error| error.to_string())?;
    record.push(b'\n');
    file.write_all(&record).map_err(|error| error.to_string())
}

fn limit_signature(status: Option<&Value>) -> String {
    let signature = status
        .and_then(|value| value.get("limits"))
        .and_then(Value::as_array)
        .map(|limits| {
            limits
                .iter()
                .map(|limit| {
                    serde_json::json!({
                        "type": limit.get("type"),
                        "remaining": limit.get("remaining_percent"),
                        "reset": limit.get("resets_at").or_else(|| limit.get("reset_text")),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    serde_json::to_string(&signature).unwrap_or_default()
}

pub fn append_history_if_changed(
    history_dir: &Path,
    status: &Value,
    previous: Option<&Value>,
) -> Result<bool, String> {
    if status.get("parse_status").and_then(Value::as_str) != Some("ok") {
        return Ok(false);
    }
    if let Some(previous) = previous {
        let changed = limit_signature(Some(status)) != limit_signature(Some(previous));
        let previous_time = previous
            .get("captured_at")
            .and_then(Value::as_str)
            .and_then(crate::datetime::parse);
        let current_time = status
            .get("captured_at")
            .and_then(Value::as_str)
            .and_then(crate::datetime::parse);
        let silent_too_long = previous_time
            .zip(current_time)
            .is_some_and(|(before, after)| (after - before).whole_minutes() >= 30);
        if !changed && !silent_too_long {
            return Ok(false);
        }
    }
    append_history(history_dir, status)?;
    Ok(true)
}

#[derive(PartialEq, Eq, Clone)]
pub struct HistoryFile {
    pub path: PathBuf,
    size: u64,
    modified: std::time::SystemTime,
}

pub fn history_files(history_dir: &Path, maximum_files: usize) -> Vec<HistoryFile> {
    if !fs::symlink_metadata(history_dir).is_ok_and(|m| m.is_dir() && !is_reparse(&m)) {
        return Vec::new();
    }
    let Ok(entries) = fs::read_dir(history_dir) else {
        return Vec::new();
    };
    let mut files = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "jsonl" {
                return None;
            }
            let meta = entry.metadata().ok()?;
            if !meta.is_file() || is_reparse(&meta) {
                return None;
            }
            Some(HistoryFile {
                path,
                size: meta.len(),
                modified: meta.modified().ok()?,
            })
        })
        .collect::<Vec<_>>();
    files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    files.drain(..files.len().saturating_sub(maximum_files));
    files
}

pub fn read_json_lines(path: &Path) -> Vec<Value> {
    let Some(bytes) = read_bounded(path, 4 * 1024 * 1024) else {
        return Vec::new();
    };
    bytes
        .rsplit(|b| *b == b'\n')
        .filter(|line| !line.is_empty() && line.len() <= 16 * 1024)
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .take(2048)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_history_is_deduplicated() {
        let root = std::env::temp_dir().join(format!("usage-storage-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let first = serde_json::json!({
            "captured_at": "2026-07-18T09:00:00+09:00",
            "parse_status": "ok",
            "limits": [{"type": "five_hour", "remaining_percent": 50}]
        });
        let same = serde_json::json!({
            "captured_at": "2026-07-18T09:10:00+09:00",
            "parse_status": "ok",
            "limits": [{"type": "five_hour", "remaining_percent": 50}]
        });
        assert!(append_history_if_changed(&root, &first, None).unwrap());
        assert!(!append_history_if_changed(&root, &same, Some(&first)).unwrap());
        let files = history_files(&root, 30);
        assert_eq!(files.len(), 1);
        assert_eq!(read_json_lines(&files[0].path).len(), 1);
        let _ = fs::remove_dir_all(root);
    }
}
