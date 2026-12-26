use crate::projects::{Books, Log};
use crate::storage::{home_dir, replace_file};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageRow {
    pub provider: String,
    pub date: String,
    pub model: String,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_output_tokens: u64,
    pub total_tokens: u64,
    pub events: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Codex,
    Claude,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Codex, Self::Claude];

    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
        }
    }

    pub fn root(self) -> PathBuf {
        home_dir().join(match self {
            Self::Codex => ".codex/sessions",
            Self::Claude => ".claude/projects",
        })
    }

    pub fn status_file(self) -> &'static str {
        match self {
            Self::Codex => "status.json",
            Self::Claude => "claude-status.json",
        }
    }
}

#[derive(Deserialize, Serialize)]
struct CacheEntry {
    provider: String,
    modified_ms: u64,
    size: u64,
    rows: Vec<UsageRow>,
    #[serde(skip)]
    generation: u64,
    #[serde(skip)]
    cursor: Option<Cursor>,
    #[serde(skip)]
    log: Option<Arc<Log>>,
}

#[derive(Default, Deserialize, Serialize)]
struct UsageCache {
    schema_version: u32,
    files: HashMap<String, CacheEntry>,
}

#[derive(Default)]
pub struct UsageIndex {
    cache: UsageCache,
    generation: u64,
    dirty: bool,
    rows: [Vec<UsageRow>; 2],
    loaded: [bool; 2],
    latest: [Option<PathBuf>; 2],
}

#[derive(Default)]
pub struct Scan {
    pub changed: bool,
    pub activity: bool,
    pub limits: Option<Value>,
}

// Only the parser's aggregate state survives an append. No session text is cached.
struct Cursor {
    model: String,
    created: Option<SystemTime>,
    boundary: [u8; 32],
}

fn modified_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |t| t.as_millis() as u64)
}

fn safe_integer(value: Option<&Value>) -> u64 {
    value.and_then(Value::as_u64).unwrap_or(0)
}

fn kst_date(value: Option<&str>, fallback: &str) -> String {
    value
        .and_then(crate::datetime::parse)
        .and_then(|t| t.checked_to_offset(crate::datetime::KST))
        .map_or_else(|| fallback.to_string(), |t| t.date().to_string())
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    metadata.is_symlink()
}

// Bound memory even for an incomplete JSONL record or an embedded file attachment.
fn visit_records(file: fs::File, size: u64, mut visit: impl FnMut(Value)) -> std::io::Result<bool> {
    const MAX_RECORD: u64 = 4 * 1024 * 1024;
    let mut input = BufReader::new(file.take(size));
    let mut line = Vec::new();
    let mut complete = true;
    loop {
        line.clear();
        let len = input
            .by_ref()
            .take(MAX_RECORD)
            .read_until(b'\n', &mut line)?;
        if len == 0 {
            return Ok(complete);
        }
        complete = line.ends_with(b"\n");
        if !complete && len as u64 == MAX_RECORD {
            complete = input.skip_until(b'\n')? > 0;
            continue;
        }
        if let Ok(record) = serde_json::from_slice(&line) {
            visit(record);
        }
    }
}

fn codex_date(record: &Value, file_path: &Path) -> String {
    let timestamp = record.get("timestamp").and_then(Value::as_str).or_else(|| {
        record
            .get("payload")
            .and_then(|payload| payload.get("timestamp"))
            .and_then(Value::as_str)
    });
    let fallback = file_path
        .file_name()
        .and_then(|value| value.to_str())
        .and_then(|name| name.strip_prefix("rollout-"))
        .and_then(|name| name.get(..10))
        .filter(|s| {
            time::Date::parse(s, time::macros::format_description!("[year]-[month]-[day]")).is_ok()
        })
        .unwrap_or("unknown");
    kst_date(timestamp, fallback)
}

fn codex_model(record: &Value) -> Option<&str> {
    let payload = record.get("payload")?;
    payload.get("model").and_then(Value::as_str).or_else(|| {
        payload
            .get("collaboration_mode")?
            .get("settings")?
            .get("model")?
            .as_str()
    })
}

fn codex_usage<'a>(record: &'a Value, key: &str) -> Option<&'a Value> {
    record.get("payload")?.get("info")?.get(key)?.as_object()?;
    record.get("payload")?.get("info")?.get(key)
}

fn codex_row(date: String, model: String, usage: &Value) -> UsageRow {
    UsageRow {
        provider: "codex".to_string(),
        date,
        model,
        input_tokens: safe_integer(usage.get("input_tokens")),
        cached_input_tokens: safe_integer(usage.get("cached_input_tokens")),
        cache_creation_input_tokens: 0,
        output_tokens: safe_integer(usage.get("output_tokens")),
        reasoning_output_tokens: safe_integer(usage.get("reasoning_output_tokens")),
        total_tokens: safe_integer(usage.get("total_tokens")),
        events: 1,
    }
}

// Check the previous end of the file before resuming an append. A truncation
// followed by rapid regrowth can preserve creation time and increase size.
fn boundary(file: &mut fs::File, end: u64) -> std::io::Result<[u8; 32]> {
    use sha2::{Digest, Sha256};
    let mut bytes = [0_u8; 1024];
    let length = end.min(bytes.len() as u64) as usize;
    file.seek(SeekFrom::Start(end - length as u64))?;
    file.read_exact(&mut bytes[..length])?;
    Ok(Sha256::digest(&bytes[..length]).into())
}

fn model_id(model: &str) -> &str {
    if !model.is_empty()
        && model.len() <= 128
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:/@[]".contains(&b))
    {
        model
    } else {
        "unknown"
    }
}

struct Parsed {
    rows: Vec<UsageRow>,
    log: Log,
    cursor: Option<Cursor>,
}

fn parse_codex(
    mut file: fs::File,
    file_path: &Path,
    metadata: &fs::Metadata,
    previous: Option<&CacheEntry>,
    scan: &mut Scan,
) -> std::io::Result<Parsed> {
    let created = metadata.created().ok();
    let end_hash = boundary(&mut file, metadata.len())?;
    let mut rows = Vec::new();
    let mut model = "unknown".to_string();
    let mut last_total = None;
    let mut log = Log::default();
    let mut offset = 0;
    if let Some(entry) = previous
        && entry.size < metadata.len()
        && let Some(cursor) = &entry.cursor
        && let Some(prior) = &entry.log
        && cursor.created == created
        && cursor.boundary == boundary(&mut file, entry.size)?
    {
        offset = entry.size;
        model.clone_from(&cursor.model);
        rows.clone_from(&entry.rows);
        log.clone_from(prior);
    }
    file.seek(SeekFrom::Start(offset))?;
    let complete = visit_records(file, metadata.len() - offset, |record| {
        log.codex(&record);
        if let Some(next_model) = codex_model(&record) {
            model = model_id(next_model).to_string();
        }
        if let Some(usage) = codex_usage(&record, "last_token_usage") {
            if !log.duplicate(&record["payload"]["info"]) {
                let row = codex_row(codex_date(&record, file_path), model.clone(), usage);
                let slot = log.slot(&row, &record);
                log.credit(slot, &row);
                rows.push(row);
            }
        } else if rows.is_empty()
            && let Some(total) = codex_usage(&record, "total_token_usage")
        {
            last_total = Some(codex_row(
                codex_date(&record, file_path),
                model.clone(),
                total,
            ));
        }
        if let Some(status) = crate::collector::session_limits(&record)
            && crate::collector::is_newer(&status, scan.limits.as_ref())
        {
            scan.limits = Some(status);
        }
    })?;
    // A cumulative-only record cannot identify individual turns. Read it
    // again if later events arrive rather than adding it to those events.
    let cumulative_only = rows.is_empty() && last_total.is_some();
    if cumulative_only && let Some(total) = last_total {
        log = Log::default();
        let slot = log.slot(&total, &Value::Null);
        log.credit(slot, &total);
        rows.push(total);
    }
    let cursor = (complete && !cumulative_only).then_some(Cursor {
        model,
        created,
        boundary: end_hash,
    });
    Ok(Parsed {
        rows: merge_rows(rows),
        cursor,
        log,
    })
}

fn claude_row(date: String, model: String, usage: &Value) -> UsageRow {
    let input = safe_integer(usage.get("input_tokens"));
    let cached = safe_integer(usage.get("cache_read_input_tokens"));
    let cache_write = safe_integer(usage.get("cache_creation_input_tokens"));
    let output = safe_integer(usage.get("output_tokens"));
    UsageRow {
        provider: "claude".to_string(),
        date,
        model,
        input_tokens: input,
        cached_input_tokens: cached,
        cache_creation_input_tokens: cache_write,
        output_tokens: output,
        reasoning_output_tokens: 0,
        total_tokens: input
            .saturating_add(cached)
            .saturating_add(cache_write)
            .saturating_add(output),
        events: 1,
    }
}

fn parse_claude(file: fs::File, size: u64) -> std::io::Result<Parsed> {
    let mut rows = HashMap::<String, (UsageRow, usize)>::new();
    let mut log = Log::default();
    let mut model = "unknown".to_string();
    let mut missing_id = 0_u64;
    visit_records(file, size, |record| {
        log.claude(&record);
        if record.get("type").and_then(Value::as_str) != Some("assistant") {
            return;
        }
        let Some(message) = record.get("message") else {
            return;
        };
        if let Some(next_model) = message.get("model").and_then(Value::as_str) {
            model = model_id(next_model).to_string();
        }
        let Some(usage) = message.get("usage").filter(|value| value.is_object()) else {
            return;
        };
        let identifier = message
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| {
                missing_id += 1;
                format!("__missing_id__:{missing_id}")
            });
        let row = claude_row(
            kst_date(record.get("timestamp").and_then(Value::as_str), "unknown"),
            model.clone(),
            usage,
        );
        let slot = log.slot(&row, &record);
        rows.insert(identifier, (row, slot));
    })?;
    let rows = rows
        .into_values()
        .map(|(row, slot)| {
            log.credit(slot, &row);
            row
        })
        .collect();
    Ok(Parsed {
        rows: merge_rows(rows),
        log,
        cursor: None,
    })
}

fn merge_rows(rows: Vec<UsageRow>) -> Vec<UsageRow> {
    let mut merged = HashMap::<(String, String, String), UsageRow>::new();
    for row in rows {
        let key = (row.provider.clone(), row.date.clone(), row.model.clone());
        let target = merged.entry(key).or_insert_with(|| UsageRow {
            provider: row.provider.clone(),
            date: row.date.clone(),
            model: row.model.clone(),
            ..UsageRow::default()
        });
        target.input_tokens = target.input_tokens.saturating_add(row.input_tokens);
        target.cached_input_tokens = target
            .cached_input_tokens
            .saturating_add(row.cached_input_tokens);
        target.cache_creation_input_tokens = target
            .cache_creation_input_tokens
            .saturating_add(row.cache_creation_input_tokens);
        target.output_tokens = target.output_tokens.saturating_add(row.output_tokens);
        target.reasoning_output_tokens = target
            .reasoning_output_tokens
            .saturating_add(row.reasoning_output_tokens);
        target.total_tokens = target.total_tokens.saturating_add(row.total_tokens);
        target.events = target.events.saturating_add(row.events);
    }
    let mut rows = merged.into_values().collect::<Vec<_>>();
    rows.sort_by(|left, right| {
        right
            .date
            .cmp(&left.date)
            .then_with(|| left.provider.cmp(&right.provider))
            .then_with(|| left.model.cmp(&right.model))
    });
    rows
}

impl UsageIndex {
    pub fn load(path: &Path) -> Self {
        let cache = crate::storage::read_bounded(path, 64 * 1024 * 1024)
            .and_then(|bytes| serde_json::from_slice::<UsageCache>(&bytes).ok())
            .filter(|cache| cache.schema_version == 1)
            .unwrap_or_default();
        Self {
            cache,
            ..Self::default()
        }
    }

    pub fn save(&mut self, path: &Path) {
        if self.dirty {
            self.cache.schema_version = 1;
            if let Ok(bytes) = serde_json::to_vec(&self.cache)
                && replace_file(path, &bytes).is_ok()
            {
                self.dirty = false;
            }
        }
    }

    pub fn rows(&self, provider: Provider) -> &[UsageRow] {
        &self.rows[provider as usize]
    }

    pub fn books(&self, visible: impl Fn(Provider) -> bool) -> Books {
        Books {
            logs: Provider::ALL.map(|provider| {
                if !visible(provider) {
                    return Vec::new();
                }
                self.cache
                    .files
                    .values()
                    .filter(|e| e.provider == provider.name() && !e.rows.is_empty())
                    .filter_map(|e| e.log.clone())
                    .collect()
            }),
        }
    }

    // NTFS can defer directory notifications and directory-entry lengths while
    // a session writer has the file open. Probe just the latest known writer.
    pub fn latest_changed(&self, provider: Provider) -> bool {
        let Some(path) = self.latest[provider as usize].as_ref() else {
            return false;
        };
        let Some(entry) = self.cache.files.get(path.to_string_lossy().as_ref()) else {
            return false;
        };
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                !is_link(&meta)
                    && (meta.len() != entry.size || modified_ms(&meta) != entry.modified_ms)
            }
            Err(err) => err.kind() == std::io::ErrorKind::NotFound,
        }
    }

    pub fn scan(&mut self, provider: Provider, root: &Path) -> Scan {
        let mut scan = Scan::default();
        let name = provider.name();
        let idx = provider as usize;
        self.generation += 1;
        let mut pending = vec![root.to_path_buf()];
        let mut complete = true;
        let mut projects_changed = false;
        let recent = SystemTime::now() - Duration::from_secs(3600);
        let mut newest = None;
        while let Some(directory) = pending.pop() {
            if fs::symlink_metadata(&directory).is_ok_and(|m| is_link(&m)) {
                continue;
            }
            let Ok(entries) = fs::read_dir(directory) else {
                complete = false;
                continue;
            };
            for item in entries {
                let Ok(entry) = item else {
                    complete = false;
                    continue;
                };
                // On Windows, DirEntry already has the directory enumeration metadata.
                let Ok(meta) = entry.metadata() else {
                    complete = false;
                    continue;
                };
                if is_link(&meta) {
                    continue;
                }
                let path = entry.path();
                if meta.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !meta.is_file() || path.extension().is_none_or(|v| v != "jsonl") {
                    continue;
                }
                let meta = if self.latest[idx].as_ref() == Some(&path)
                    || meta.modified().is_ok_and(|time| time >= recent)
                {
                    match fs::symlink_metadata(&path) {
                        Ok(current) if current.is_file() && !is_link(&current) => current,
                        _ => {
                            complete = false;
                            continue;
                        }
                    }
                } else {
                    meta
                };
                let key = path.to_string_lossy();
                let modified_ms = modified_ms(&meta);
                if newest.as_ref().is_none_or(|(time, _)| modified_ms > *time) {
                    newest = Some((modified_ms, path.clone()));
                }
                let mut previous = self
                    .cache
                    .files
                    .get_mut(key.as_ref())
                    .filter(|entry| entry.provider == name);
                let unchanged = previous.as_deref().is_some_and(|entry| {
                    entry.modified_ms == modified_ms && entry.size == meta.len()
                });
                if let Some(entry) = previous.as_deref_mut()
                    && unchanged
                    && (entry.log.is_some() || entry.rows.is_empty())
                {
                    entry.generation = self.generation;
                    continue;
                }
                let parsed = fs::File::open(&path).and_then(|file| match provider {
                    Provider::Codex => {
                        parse_codex(file, &path, &meta, previous.as_deref(), &mut scan)
                    }
                    Provider::Claude => parse_claude(file, meta.len()),
                });
                let Ok(Parsed {
                    rows,
                    mut log,
                    cursor,
                }) = parsed
                else {
                    complete = false;
                    continue;
                };
                log.bind_session(name, &key);
                scan.activity |= !unchanged;
                projects_changed |= !unchanged
                    && !log
                        .matches_tasks(previous.as_deref().and_then(|entry| entry.log.as_deref()));
                // Hydration may also correct older cached totals.
                self.dirty |= unchanged && previous.as_deref().is_some_and(|e| e.rows != rows);
                self.cache.files.insert(
                    key.into_owned(),
                    CacheEntry {
                        provider: name.to_string(),
                        modified_ms,
                        size: meta.len(),
                        rows,
                        cursor,
                        log: (!log.is_empty() || provider == Provider::Codex)
                            .then(|| Arc::new(log)),
                        generation: self.generation,
                    },
                );
            }
        }
        let count = self.cache.files.len();
        self.latest[idx] = newest.map(|(_, path)| path);
        if complete {
            self.cache
                .files
                .retain(|_, entry| entry.provider != name || entry.generation == self.generation);
        }
        scan.changed = scan.activity || self.cache.files.len() != count;
        self.dirty |= scan.changed;
        if !self.loaded[idx] || scan.changed {
            let rows = merge_rows(
                self.cache
                    .files
                    .values()
                    .filter(|entry| entry.provider == name)
                    .flat_map(|entry| entry.rows.iter().cloned())
                    .collect(),
            );
            // Tool failures and a directory change can affect a task even
            // when the date/model totals have not changed.
            scan.changed &= projects_changed || self.rows[idx] != rows;
            self.rows[idx] = rows;
            self.loaded[idx] = true;
        }
        scan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn rapid_rewrite_and_large_counters_keep_valid_totals() {
        let root = std::env::temp_dir().join(format!("usage-rewrite-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let file = root.join("log.jsonl");
        let mut index = UsageIndex::default();
        let old = r#"{"payload":{"info":{"last_token_usage":{"total_tokens":123}}}}"#;
        let replacement = r#"{"payload":{"model":"private words","info":{"last_token_usage":{"total_tokens":18446744073709551615}}}}"#;
        fs::write(&file, format!("{old}\n")).unwrap();
        index.scan(Provider::Codex, &root);
        fs::write(&file, format!("{replacement}\n{replacement}\n")).unwrap();
        index.scan(Provider::Codex, &root);
        let rows = index.rows(Provider::Codex);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].model, "unknown");
        assert_eq!(rows[0].events, 2);
        assert_eq!(rows[0].total_tokens, u64::MAX);
        fs::remove_file(file).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    #[ignore = "manual performance measurement with synthetic files"]
    fn live_usage_timing() {
        let root = std::env::temp_dir().join(format!("usage-timing-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let codex = root.join("codex");
        let claude = root.join("claude");
        fs::create_dir(&codex).unwrap();
        fs::create_dir(&claude).unwrap();
        let path = codex.join("live.jsonl");
        let cache = root.join("cache.json");
        let record = r#"{"type":"event_msg","timestamp":"2026-07-18T01:01:00Z","payload":{"type":"token_count","model":"gpt-5.5","info":{"last_token_usage":{"total_tokens":1250}},"rate_limits":{"limit_id":"codex","primary":{"used_percent":25,"window_minutes":300}}}}"#;
        for i in 0..2000 {
            fs::write(claude.join(format!("{i:05}.jsonl")), "{}\n").unwrap();
        }
        fs::write(&path, format!("{record}\n").repeat(1000)).unwrap();
        let mut index = UsageIndex::default();
        index.scan(Provider::Codex, &codex);
        index.scan(Provider::Claude, &claude);
        index.save(&cache);
        let mut times = vec![];
        for i in 1..=7 {
            let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(f, "{record}").unwrap();
            drop(f);
            let start = std::time::Instant::now();
            index.scan(Provider::Codex, &codex);
            let rows = index.rows(Provider::Codex);
            times.push(start.elapsed().as_micros());
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].total_tokens, (1000 + i) * 1250);
        }
        times.sort();
        println!(
            "incremental 2001 files / change one / median {} us {:?}",
            times[3], times
        );
        fs::remove_dir_all(root).unwrap();
    }

    fn write_lines(path: &Path, records: &[Value]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(path).unwrap();
        for record in records {
            writeln!(file, "{record}").unwrap();
        }
    }

    #[test]
    fn local_files_are_deduplicated_and_cached() {
        let root = std::env::temp_dir().join(format!("usage-reader-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let codex = root.join("codex");
        let claude = root.join("claude");
        write_lines(
            &codex.join("rollout-2026-07-18T100000.jsonl"),
            &[
                serde_json::json!({"timestamp":"2026-07-18T01:00:00Z","payload":{"model":"gpt-5.3-codex"}}),
                serde_json::json!({"timestamp":"2026-07-18T01:01:00Z","payload":{"info":{"last_token_usage":{"input_tokens":1000,"cached_input_tokens":400,"output_tokens":250,"reasoning_output_tokens":50,"total_tokens":1250}}}}),
            ],
        );
        let message = serde_json::json!({"type":"assistant","timestamp":"2026-07-18T02:00:00Z","message":{"id":"msg-1","model":"claude-sonnet-4-5","usage":{"input_tokens":500,"cache_read_input_tokens":200,"cache_creation_input_tokens":100,"output_tokens":300}}});
        write_lines(&claude.join("session.jsonl"), &[message.clone(), message]);
        let cache = root.join("cache.json");
        let mut index = UsageIndex::load(&cache);
        index.scan(Provider::Codex, &codex);
        index.scan(Provider::Claude, &claude);
        let rows = [index.rows(Provider::Codex), index.rows(Provider::Claude)].concat();
        index.save(&cache);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.iter()
                .find(|row| row.provider == "claude")
                .unwrap()
                .total_tokens,
            1100
        );
        let mut restored = UsageIndex::load(&cache);
        assert!(!restored.scan(Provider::Codex, &codex).changed);
        assert!(!restored.scan(Provider::Claude, &claude).changed);
        assert_eq!(
            [
                restored.rows(Provider::Codex),
                restored.rows(Provider::Claude)
            ]
            .concat(),
            rows
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn appends_partial_lines_truncation_and_deletion_keep_exact_counts() {
        let root = std::env::temp_dir().join(format!("usage-activity-{}", std::process::id()));
        let path = root.join("session.jsonl");
        let mut index = UsageIndex::default();
        let provider = Provider::Codex;
        write_lines(&path, &[serde_json::json!({"payload":{"model":"gpt-5.5"}})]);
        assert!(index.scan(provider, &root).activity);
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        let line = r#"{"payload":{"info":{"last_token_usage":{"total_tokens":10}}}}"#;
        writeln!(file, "{line}").unwrap();
        assert!(index.latest_changed(provider));
        assert!(index.scan(provider, &root).activity);
        assert_eq!(index.rows(provider)[0].model, "gpt-5.5");
        write!(file, "{}", &line[..20]).unwrap();
        index.scan(provider, &root);
        writeln!(file, "{}", &line[20..]).unwrap();
        index.scan(provider, &root);
        assert_eq!(index.rows(provider)[0].total_tokens, 20);
        drop(file);
        fs::write(&path, format!("{line}\n")).unwrap();
        assert!(index.scan(provider, &root).changed);
        assert_eq!(index.rows(provider)[0].total_tokens, 10);
        fs::remove_file(path).unwrap();
        assert!(index.scan(provider, &root).changed);
        assert!(index.rows(provider).is_empty());
        let _ = fs::remove_dir_all(root);
    }
}
