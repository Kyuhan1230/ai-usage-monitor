//! Per-directory accounting lives in memory. Paths in a log are untrusted labels,
//! never filesystem targets. No prompt, tool input or session id is exported.
use crate::usage::UsageRow;
#[path = "review.rs"]
pub mod review;
#[path = "savings.rs"]
mod savings;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Directory {
    key: String,
    path: String,
    name: String,
}

fn directory(raw: &str) -> Option<Directory> {
    if raw.len() > 2048 || raw.chars().any(|c| c.is_control() ||
        matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')) {
        return None;
    }
    let path = raw.replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let windows = path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && path.get(1..3) == Some(":/");
    // Do not resolve network locations, device names or relative paths.
    if !windows && (!path.starts_with('/') || path.starts_with("//")) {
        return None;
    }
    let mut parts = Vec::new();
    for component in path[if windows { 3 } else { 1 }..].split('/') {
        match component {
            "" | "." => continue,
            ".." => {
                parts.pop()?;
            }
            _ if component.contains(['<', '>', '"', '|', '?', '*', ':']) => return None,
            _ => parts.push(component),
        }
    }
    let prefix = if windows {
        path[..3].to_ascii_uppercase()
    } else {
        "/".into()
    };
    let name = parts
        .last()
        .map_or_else(|| prefix.clone(), |s| s.to_string());
    let path = prefix + &parts.join("/");
    let normalized = if windows {
        path.to_lowercase()
    } else {
        path.clone()
    };
    let key = format!("{:x}", Sha256::digest(normalized.as_bytes()))[..24].to_owned();
    Some(Directory { key, name, path })
}

#[derive(Clone, Default, PartialEq)]
struct Activity {
    calls: [u32; 5],
    errors: u32,
    repeat: u32,
    repeated_kind: usize,
    waits: u32,
    idle: u32,
    after_idle: bool,
}

const KINDS: [&str; 5] = ["run", "edit", "read", "search", "other"];

#[derive(Clone, Default, PartialEq)]
struct Task {
    dir: Arc<Directory>,
    number: u32,
    at: Option<i64>,
    date: String,
    model: String,
    total: u64,
    uncached: u64,
    cached: u64,
    output: u64,
    events: u64,
    activity: Activity,
    long_inputs: u64,
    after_idle_tokens: u64,
}

impl Task {
    fn add(&mut self, row: &UsageRow) {
        let uncached = if row.provider == "codex" {
            row.input_tokens.saturating_sub(row.cached_input_tokens)
        } else {
            row.input_tokens
                .saturating_add(row.cache_creation_input_tokens)
        };
        if row.provider == "codex" && row.input_tokens >= 200_000 {
            self.long_inputs += 1;
        }
        if std::mem::take(&mut self.activity.after_idle) {
            self.after_idle_tokens = self.after_idle_tokens.saturating_add(row.total_tokens);
        }
        self.total = self.total.saturating_add(row.total_tokens);
        self.uncached = self.uncached.saturating_add(uncached);
        self.cached = self.cached.saturating_add(row.cached_input_tokens);
        self.output = self.output.saturating_add(row.output_tokens);
        self.events = self.events.saturating_add(row.events);
        if self.model.is_empty() {
            self.model.clone_from(&row.model);
        } else if self.model != row.model {
            self.model = "mixed".into();
        }
    }

    fn signals(&self) -> [bool; 3] {
        [
            self.activity.repeat >= 3,
            self.activity.errors >= 2,
            self.events >= 5
                && self.uncached >= 50_000
                && self.uncached >= self.output.saturating_mul(20),
        ]
    }

    fn flagged(&self) -> bool {
        self.signals().contains(&true) || self.activity.idle >= 3 || self.long_inputs >= 5
    }

    fn view(&self, provider: &str) -> Value {
        let [repeat, failures, large_input] = self.signals();
        let activity = &self.activity;
        let kind = activity
            .calls
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .max_by_key(|(_, n)| **n)
            .map_or("chat", |(i, _)| KINDS[i]);
        json!({
            "provider":provider, "directory":self.dir.name, "key":self.dir.key,
            "at":self.at, "date":self.date, "number":self.number, "model":self.model,
            "tokens":self.total, "uncached":self.uncached, "cached":self.cached, "output":self.output,
            "events":self.events, "kind":kind, "calls":activity.calls.iter().map(|v|*v as u64).sum::<u64>(),
            "errors":activity.errors, "maxSame":activity.repeat, "sameKind":KINDS[activity.repeated_kind],
            "repeated":repeat,"failures":failures,"largeInput":large_input,
            "waits":activity.waits,"idle":activity.idle,"longInputs":self.long_inputs,
            "afterIdleTokens":self.after_idle_tokens
        })
    }
}

// Retain only bounded fingerprints for equality within one task, in RAM.
#[derive(Clone, Default)]
pub struct Log {
    tasks: Vec<Task>,
    project: Option<Arc<Directory>>,
    session: Directory,
    waiting: HashSet<[u8; 32]>,
    compacted: bool,
    previous_total: Option<[u8; 32]>,
    dir: Arc<Directory>,
    number: u32,
    at: Option<i64>,
    turn: Option<[u8; 32]>,
    current: Option<usize>,
    pending: Activity,
    seen: HashMap<[u8; 32], u32>,
    tool_ids: HashSet<[u8; 32]>,
    previous_usage: Option<[u8; 32]>,
}

fn timestamp(record: &Value) -> Option<i64> {
    crate::datetime::parse(record["timestamp"].as_str()?).map(crate::datetime::millis)
}

fn fingerprint(name: &str, value: &Value) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(name.as_bytes());
    digest.update([0]);
    let _ = serde_json::to_writer(&mut digest, value);
    digest.finalize().into()
}

fn usage_pair(cumulative: &Value, last: &Value) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(fingerprint("total", cumulative));
    digest.update(fingerprint("last", last));
    digest.finalize().into()
}

fn empty_wait(text: &str) -> bool {
    let mut lines = text.trim().lines();
    lines
        .next()
        .and_then(|s| s.strip_prefix("Script running with cell ID "))
        .is_some_and(|s| !s.is_empty() && s.len() <= 80)
        && lines
            .next()
            .is_some_and(|s| s.starts_with("Wall time ") && s.ends_with(" seconds"))
        && lines.next() == Some("Output:")
        && lines.next().is_none()
}

impl Log {
    pub fn bind_session(&mut self, provider: &str, file: &str) {
        if self.tasks.is_empty() || !self.session.key.is_empty() {
            return;
        }
        let key = format!("{:x}", Sha256::digest(format!("{provider}\0{file}")))[..24].to_owned();
        let date = &self.tasks[0].date;
        let channel = if provider == "codex" {
            "Codex"
        } else {
            "Claude"
        };
        let name = format!("{channel} · {date} · {}", &key[..6]);
        self.session = Directory {
            key,
            name,
            path: String::new(),
        };
    }
    fn group<'a>(&'a self, task: &'a Task, group: Group) -> &'a Directory {
        match group {
            Group::Directory => &task.dir,
            Group::Project => self.project.as_deref().unwrap_or(&task.dir),
            Group::Session => &self.session,
        }
    }

    pub fn matches_tasks(&self, prior: Option<&Self>) -> bool {
        prior.map_or(self.tasks.is_empty(), |other| {
            other.tasks == self.tasks
                && other.project == self.project
                && other.session == self.session
        })
    }

    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    fn begin(&mut self, record: &Value) {
        self.current = None;
        self.pending = Activity::default();
        self.seen.clear();
        self.tool_ids.clear();
        self.waiting.clear();
        self.number = self.number.saturating_add(1);
        self.at = timestamp(record);
    }

    fn cwd(&mut self, raw: &Value, record: &Value) {
        if raw.is_null() {
            return;
        }
        let dir = raw.as_str().and_then(directory).unwrap_or_default();
        if self.dir.key != dir.key {
            if self.current.is_some() {
                self.begin(record);
            }
            self.dir = Arc::new(dir);
            if self.project.is_none() && !self.dir.key.is_empty() {
                self.project = Some(self.dir.clone());
            }
        }
    }

    fn activity(&mut self) -> &mut Activity {
        match self.current {
            Some(i) => &mut self.tasks[i].activity,
            None => &mut self.pending,
        }
    }

    fn error(&mut self) {
        let a = self.activity();
        a.errors = a.errors.saturating_add(1);
    }

    fn tool(&mut self, name: &str, input: &Value, id: &Value) {
        if (id.is_number() || id.as_str().is_some_and(|s| !s.is_empty()))
            && self.tool_ids.len() < 2048
            && !self.tool_ids.insert(fingerprint("tool_id", id))
        {
            return;
        }
        let kind = match name {
            "exec" | "exec_command" | "shell" | "shell_command" | "Bash" | "PowerShell" => 0,
            "apply_patch" | "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => 1,
            "Read" | "read_file" | "list_dir" => 2,
            "Grep" | "Glob" | "WebSearch" | "web_search" | "search" => 3,
            // Polling an existing operation is not a retry.
            "wait" => {
                if !id.is_null() && self.waiting.len() < 512 {
                    self.waiting.insert(fingerprint("wait", id));
                }
                let a = self.activity();
                a.waits = a.waits.saturating_add(1);
                return;
            }
            "write_stdin" | "TaskOutput" | "" => return,
            _ => 4,
        };
        let a = self.activity();
        a.calls[kind] = a.calls[kind].saturating_add(1);
        if input.is_null() || input.as_str().is_some_and(str::is_empty) {
            return;
        }
        let key = fingerprint(name, input);
        if self.seen.len() >= 512 && !self.seen.contains_key(&key) {
            return;
        }
        let value = self.seen.entry(key).or_default();
        *value = value.saturating_add(1);
        let count = *value;
        let a = self.activity();
        if count > a.repeat {
            a.repeat = count;
            a.repeated_kind = kind;
        }
    }

    pub fn codex(&mut self, record: &Value) {
        let p = &record["payload"];
        match (record["type"].as_str(), p["type"].as_str()) {
            (Some("session_meta"), _) => self.cwd(&p["cwd"], record),
            (Some("compacted"), _) => self.compacted = true,
            (Some("response_item"), Some("function_call_output"))
                if !self.waiting.is_empty()
                    && self.waiting.remove(&fingerprint("wait", &p["call_id"])) =>
            {
                // A wait that only reports an active cell and has no output. Never retain text.
                if p["output"].as_str().is_some_and(empty_wait) {
                    let a = self.activity();
                    a.idle = a.idle.saturating_add(1);
                    a.after_idle = true;
                }
            }
            (Some("turn_context"), _) | (Some("event_msg"), Some("task_started")) => {
                let id = p["turn_id"]
                    .as_str()
                    .map(|s| Sha256::digest(s.as_bytes()).into());
                if record["type"] == "event_msg"
                    || (id.is_some() && self.turn.is_some() && self.turn != id)
                {
                    self.begin(record);
                }
                if id.is_some() {
                    self.turn = id;
                }
                self.cwd(&p["cwd"], record);
            }
            (Some("response_item"), Some("function_call" | "custom_tool_call")) => {
                self.tool(
                    p["name"].as_str().unwrap_or_default(),
                    p.get("arguments").unwrap_or(&p["input"]),
                    &p["call_id"],
                );
            }
            (Some("event_msg"), Some("exec_command_end"))
                if p["exit_code"].as_i64().is_some_and(|code| code != 0) =>
            {
                self.error()
            }
            _ => {}
        }
    }

    pub fn duplicate(&mut self, info: &Value) -> bool {
        // Never deduplicate by size alone. Only an identical cumulative and
        // per-call pair identifies a repeated usage notification.
        let cumulative = &info["total_token_usage"];
        let last = &info["last_token_usage"];
        let total = cumulative["total_tokens"]
            .as_u64()
            .filter(|n| *n > 0)
            .map(|_| fingerprint("cumulative", cumulative));
        // Compaction can emit a context size with zero input/output and no
        // change in cumulative usage. It adds no usage to the thread counter.
        if std::mem::take(&mut self.compacted)
            && total.is_some()
            && self.previous_total == total
            && last["input_tokens"] == 0
            && last["output_tokens"] == 0
            && last["total_tokens"].as_u64().is_some_and(|v| v > 0)
        {
            self.previous_usage = Some(usage_pair(cumulative, last));
            return true;
        }
        self.previous_total = total;
        let next = cumulative["total_tokens"]
            .as_u64()
            .filter(|n| *n > 0)
            .map(|_| usage_pair(cumulative, last));
        let same = next.is_some() && next == self.previous_usage;
        self.previous_usage = next;
        same
    }

    pub fn claude(&mut self, r: &Value) {
        let blocks = r["message"]["content"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if r["type"] == "user" {
            let result = blocks.iter().any(|b| b["type"] == "tool_result");
            if !result && r["isMeta"] != true {
                self.begin(r);
            }
            self.cwd(&r["cwd"], r);
            for block in blocks {
                if block["type"] == "tool_result" && block["is_error"] == true {
                    self.error();
                }
            }
        } else if r["type"] == "assistant" {
            self.cwd(&r["cwd"], r);
            for block in blocks {
                if block["type"] == "tool_use" {
                    self.tool(
                        block["name"].as_str().unwrap_or_default(),
                        &block["input"],
                        &block["id"],
                    );
                }
            }
        }
    }

    pub fn slot(&mut self, row: &UsageRow, record: &Value) -> usize {
        if let Some(i) = self.current {
            if self.tasks[i].date == row.date {
                return i;
            }
            self.begin(record);
        }
        self.number = self.number.max(1);
        let index = self.tasks.len();
        self.tasks.push(Task {
            dir: self.dir.clone(),
            number: self.number,
            at: self.at.or_else(|| timestamp(record)),
            date: row.date.clone(),
            activity: std::mem::take(&mut self.pending),
            ..Task::default()
        });
        self.current = Some(index);
        index
    }

    pub fn credit(&mut self, slot: usize, row: &UsageRow) {
        self.tasks[slot].add(row);
    }
}

#[derive(Clone, Default)]
pub struct Books {
    pub logs: [Vec<Arc<Log>>; 2],
}

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Group {
    #[default]
    Directory,
    Project,
    Session,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    #[serde(default)]
    pub savings: bool,
    #[serde(default)]
    pub group: Group,
    pub provider: String,
    pub days: u16,
    pub directory: Option<String>,
    pub only_flagged: bool,
    pub project_page: usize,
    pub task_page: usize,
    // A drill-down refers to an existing session by its opaque id, never a path.
    pub focus_task: Option<(u32, Option<i64>)>,
    pub reveal: bool,
    pub search: String,
}

#[derive(Default)]
struct Totals {
    tokens: [u64; 2],
    count: usize,
    flagged: usize,
}
impl Totals {
    fn sum(&self) -> u64 {
        self.tokens[0].saturating_add(self.tokens[1])
    }
    fn add(&mut self, i: usize, task: &Task, flagged: bool) {
        self.tokens[i] = self.tokens[i].saturating_add(task.total);
        self.count += 1;
        self.flagged += usize::from(flagged);
    }
}

fn label(dir: &Directory, reveal: bool) -> String {
    if !reveal || dir.path.is_empty() {
        return dir.name.clone();
    }
    let home = crate::storage::home_dir()
        .to_string_lossy()
        .replace('\\', "/");
    if let Some(part) = dir.path.strip_prefix(&home)
        && (part.is_empty() || part.starts_with('/'))
    {
        return format!("~{part}");
    }
    dir.path.clone()
}

const PAGE: usize = 20;
fn offset(page: usize, size: usize) -> usize {
    page.min(size.saturating_sub(1) / PAGE) * PAGE
}

fn period(days: u16, now_ms: i64) -> impl Fn(&Task) -> bool {
    let day = |ms| {
        crate::datetime::from_millis(ms)
            .and_then(|t| t.checked_to_offset(crate::datetime::KST))
            .map(|t| t.date().to_string())
            .unwrap_or_default()
    };
    let first = day(now_ms.saturating_sub(i64::from(days.saturating_sub(1)) * 86_400_000));
    let today = day(now_ms);
    move |task| task.total > 0 && (days == 0 || (task.date >= first && task.date <= today))
}

impl Books {
    pub fn report(&self, q: &Query, hidden: &[String], now_ms: i64) -> Result<Value, String> {
        if !matches!(q.provider.as_str(), "all" | "codex" | "claude")
            || !matches!(q.days, 0 | 1 | 7 | 30)
            || q.search.len() > 512
            || q.directory.as_ref().is_some_and(|v| v.len() > 24)
        {
            return Err("잘못된 프로젝트 필터입니다.".into());
        }
        if q.savings {
            return Ok(self.savings(q, hidden, now_ms));
        }
        let in_period = period(q.days, now_ms);
        let mut groups = HashMap::<&str, (&Directory, Totals)>::new();
        let mut all = Totals::default();
        let mut selected = Totals::default();
        let mut tasks = Vec::new();
        for (i, provider) in ["codex", "claude"].into_iter().enumerate() {
            if (q.provider != "all" && q.provider != provider)
                || hidden.iter().any(|p| p == provider)
            {
                continue;
            }
            for (log, task) in self.logs[i]
                .iter()
                .flat_map(|log| log.tasks.iter().map(move |t| (log, t)))
            {
                if !in_period(task) {
                    continue;
                }
                let dir = log.group(task, q.group);
                let key = dir.key.as_str();
                let flagged = task.flagged();
                all.add(i, task, flagged);
                groups
                    .entry(key)
                    .or_insert_with(|| (dir, Totals::default()))
                    .1
                    .add(i, task, flagged);
                if q.directory.as_deref().is_none_or(|id| id == key) {
                    selected.add(i, task, flagged);
                    if !q.only_flagged || flagged {
                        tasks.push((provider, task, log.session.key.as_str()));
                    }
                }
            }
        }
        let selected_name = q
            .directory
            .as_ref()
            .and_then(|id| groups.get(id.as_str()))
            .map(|(dir, _)| label(dir, q.reveal));
        let count = groups.len();
        let term = q.search.trim().to_lowercase();
        let mut groups = groups
            .into_values()
            .filter(|(dir, _)| {
                term.is_empty() || label(dir, q.reveal).to_lowercase().contains(&term)
            })
            .collect::<Vec<_>>();
        groups.sort_unstable_by(|(a, x), (b, y)| {
            y.sum().cmp(&x.sum()).then_with(|| a.key.cmp(&b.key))
        });
        tasks.sort_by(|(_, a, sa), (_, b, sb)| {
            b.total
                .cmp(&a.total)
                .then_with(|| b.at.cmp(&a.at))
                .then_with(|| a.dir.key.cmp(&b.dir.key))
                .then_with(|| a.number.cmp(&b.number))
                .then_with(|| sa.cmp(sb))
        });
        let mut start = offset(q.project_page, groups.len());
        let mut task_start = offset(q.task_page, tasks.len());
        if let (Group::Session, Some(id), Some((number, at))) =
            (q.group, q.directory.as_deref(), q.focus_task)
        {
            // Locate the example only after applying the provider, date and privacy filters.
            if let Some(index) = tasks
                .iter()
                .position(|(_, t, session)| *session == id && t.number == number && t.at == at)
            {
                task_start = index / PAGE * PAGE;
                if let Some(index) = groups.iter().position(|(dir, _)| dir.key == id) {
                    start = index / PAGE * PAGE;
                }
            }
        }
        let projects = groups.iter().skip(start).take(PAGE).map(|(dir,t)|json!({
            "key":dir.key,"name":label(dir,q.reveal),"tokens":t.sum(),"codex":t.tokens[0],"claude":t.tokens[1],
            "count":t.count,"flagged":t.flagged
        })).collect::<Vec<_>>();
        let rows = tasks
            .iter()
            .skip(task_start)
            .take(PAGE)
            .map(|(p, t, session)| {
                let mut v = t.view(p);
                v["session"] = json!(session);
                v
            })
            .collect::<Vec<_>>();
        Ok(json!({
            "tokens":all.sum(),"projectCount":count,"matched":groups.len(),"count":all.count,"flagged":all.flagged,
            "selectedName":selected_name,"selectedTokens":selected.sum(),"selectedCount":selected.count,
            "selectedFlagged":selected.flagged,"pageSize":PAGE,"projectPage":start/PAGE,
            "taskPage":task_start/PAGE,"taskCount":tasks.len(),"projects":projects,"tasks":rows
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{Provider, UsageIndex};
    use std::fs;
    use std::io::Write;

    fn query() -> Query {
        Query {
            provider: "all".into(),
            ..Default::default()
        }
    }

    #[test]
    fn paths_are_lexical_and_never_opened() {
        let win = directory(r"\\?\D:\work\회사\repo\").unwrap();
        assert_eq!(win.key, directory("d:/WORK/회사/a/../Repo").unwrap().key);
        assert_ne!(win.key, directory("d:/backup/회사/repo").unwrap().key);
        assert_ne!(
            directory("/src/App").unwrap().key,
            directory("/src/app").unwrap().key
        );
        for bad in [
            "relative",
            "../a",
            "file:///outside",
            "//host/share",
            r"\\.\device",
            "/../tmp",
            "/tmp/\u{202e}abc",
            "D:/<script>",
            "C:/x\npath",
        ] {
            assert!(directory(bad).is_none());
        }
    }

    #[test]
    fn task_flags_need_evidence_and_ignore_cached_reads_and_waits() {
        let mut log = Log::default();
        for i in 0..6 {
            log.tool("wait", &json!({"id":5}), &Value::Null);
            log.tool("Bash", &json!({"command":"private"}), &json!(i / 2));
        }
        let row = UsageRow {
            provider: "codex".into(),
            input_tokens: 60_000,
            cached_input_tokens: 59_999,
            events: 5,
            ..Default::default()
        };
        let idx = log.slot(&row, &Value::Null);
        log.credit(idx, &row);
        assert_eq!(log.tasks[idx].activity.calls[0], 3);
        assert_eq!(log.tasks[idx].signals(), [true, false, false]);
        log.error();
        log.error();
        assert_eq!(log.tasks[idx].signals(), [true, true, false]);
        log.begin(&Value::Null);
        let idx = log.slot(&row, &Value::Null);
        log.credit(
            idx,
            &UsageRow {
                cached_input_tokens: 0,
                ..row
            },
        );
        assert_eq!(log.tasks[idx].signals(), [false, false, true]);
    }

    #[test]
    fn no_cost_for_context_size_after_compaction_with_flat_counter() {
        let mut log = Log::default();
        let initial = json!({"total_token_usage":{"total_tokens":500},"last_token_usage":{"input_tokens":480,"output_tokens":20,"total_tokens":500}});
        let marker = json!({"total_token_usage":{"total_tokens":500},"last_token_usage":{"input_tokens":0,"output_tokens":0,"total_tokens":250}});
        assert!(!log.duplicate(&initial));
        log.codex(&json!({"type":"compacted","payload":{}}));
        assert!(log.duplicate(&marker));
        assert!(log.duplicate(&marker));
        let mut changed = marker.clone();
        changed["total_token_usage"]["total_tokens"] = json!(750);
        log.codex(&json!({"type":"compacted","payload":{}}));
        assert!(!log.duplicate(&changed));
        log.codex(&json!({"type":"compacted","payload":{}}));
        assert!(!log.duplicate(&initial));
    }

    #[test]
    fn only_linked_empty_waits_flag_and_credit_next_record() {
        let mut log = Log::default();
        let out = |id: u32, text: &str| json!({"type":"response_item","payload":{"type":"function_call_output","call_id":id,"output":text}});
        let empty = "Script running with cell ID 123\nWall time 3.2 seconds\nOutput:\n";
        let row = UsageRow {
            provider: "codex".into(),
            input_tokens: 205_000,
            cached_input_tokens: 205_000,
            total_tokens: 205_001,
            events: 1,
            ..Default::default()
        };
        let t = log.slot(&row, &Value::Null);
        log.codex(&out(5, empty));
        for i in 0..5 {
            log.tool("wait", &Value::Null, &json!(i));
            log.codex(&out(
                i,
                if i < 3 {
                    empty
                } else {
                    "Script running with cell ID 1\nWall time 1 seconds\nOutput:\nsome progress"
                },
            ));
            log.codex(&out(i, empty));
            log.credit(t, &row);
        }
        let task = &log.tasks[0];
        assert!(task.flagged());
        assert_eq!(task.activity.waits, 5);
        assert_eq!(task.activity.idle, 3);
        assert_eq!(task.after_idle_tokens, 615003);
        assert_eq!(task.long_inputs, 5);
        assert_eq!(task.activity.repeat, 0);
    }

    #[test]
    fn codex_append_switches_projects_and_drops_duplicate_notifications() {
        let root = std::env::temp_dir().join(format!("project-append-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let cache = root.join("cache.json");
        let file = root.join("test.jsonl");
        let now = crate::datetime::millis(crate::datetime::parse("2026-12-26T15:10:00Z").unwrap());
        let event = |total: u64| {
            json!({"type":"event_msg","timestamp":"2026-12-26T15:05:00Z","payload":{"type":"token_count","info":{
            "total_token_usage":{"total_tokens":total},"last_token_usage":{"input_tokens":90,"cached_input_tokens":30,"output_tokens":10,"total_tokens":100}}}})
        };
        let mut writer = fs::File::create(&file).unwrap();
        writeln!(
            writer,
            "{}",
            json!({"type":"session_meta","payload":{"cwd":"D:/secretRoot/demo","id":"private-id"}})
        )
        .unwrap();
        writeln!(writer,"{}",json!({"type":"event_msg","timestamp":"2026-12-26T15:03:00Z","payload":{"type":"task_started","turn_id":"sensitive"}})).unwrap();
        writeln!(writer, "{}", event(100)).unwrap();
        let mut index = UsageIndex::default();
        index.scan(Provider::Codex, &root);
        writeln!(writer, "{}", event(100)).unwrap();
        for i in 0..3 {
            writeln!(writer,"{}",json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","input":"secret-command","call_id":i.to_string()}})).unwrap();
        }
        writeln!(writer, "{}", event(200)).unwrap();
        writeln!(writer,"{}",json!({"type":"turn_context","payload":{"cwd":"D:/other/demo","turn_id":"new","model":"gpt-5.5"}})).unwrap();
        writeln!(writer, "{}", event(300)).unwrap();
        drop(writer);
        index.scan(Provider::Codex, &root);
        let books = index.books(|_| true);
        let mut q = query();
        q.days = 1;
        let view = books.report(&q, &[], now).unwrap();
        assert_eq!(view["tokens"], 300);
        assert_eq!(view["projectCount"], 2);
        assert_eq!(view["tasks"][0]["tokens"], 200);
        assert_eq!(view["tasks"][0]["uncached"], 120);
        assert_eq!(view["tasks"][0]["date"], "2026-12-27");
        assert_eq!(view["flagged"], 1);
        assert_eq!(view["tasks"][0]["maxSame"], 3);
        assert_eq!(view["projects"][0]["name"], "demo");
        assert_ne!(view["projects"][0]["key"], view["projects"][1]["key"]);
        assert_eq!(
            books.report(&q, &["codex".into()], now).unwrap()["tokens"],
            0
        );
        assert_eq!(
            books.report(&q, &[], now + 86_400_000).unwrap()["tokens"],
            0
        );
        index.save(&cache);
        let disk = fs::read_to_string(&cache).unwrap();
        for item in ["secretRoot", "secret-command", "sensitive", "private-id"] {
            assert!(!view.to_string().contains(item));
            assert!(!disk.contains(item));
        }
        assert!(!disk.contains("demo"));
        q.reveal = true;
        q.directory = Some(view["projects"][0]["key"].as_str().unwrap().into());
        let view = books.report(&q, &[], now).unwrap();
        assert_eq!(view["selectedTokens"], 200);
        assert_eq!(view["selectedName"], "D:/secretRoot/demo");
        assert_eq!(view["tasks"].as_array().unwrap().len(), 1);
        let mut restored = UsageIndex::load(&cache);
        restored.scan(Provider::Codex, &root);
        assert_eq!(restored.books(|_| true).report(&q, &[], now).unwrap(), view);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn claude_replaces_message_usage_and_attributes_errors_to_the_right_task() {
        let root = std::env::temp_dir().join(format!("project-claude-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("test.jsonl");
        let mut writer = fs::File::create(&path).unwrap();
        writeln!(
            writer,
            "{}",
            json!({"type":"user","cwd":"/work/repo","message":{"content":"never-export"}})
        )
        .unwrap();
        for n in [5, 10] {
            writeln!(writer,"{}",json!({"type":"assistant","timestamp":"2026-07-01T05:00:00Z","message":{"id":"private-id","model":"claude","usage":{"input_tokens":n,"cache_read_input_tokens":11,"cache_creation_input_tokens":3,"output_tokens":2}}})).unwrap();
        }
        for _ in 0..2 {
            writeln!(writer,"{}",json!({"type":"user","message":{"content":[{"type":"tool_result","is_error":true,"content":"private-output"}]}})).unwrap();
        }
        drop(writer);
        let mut index = UsageIndex::default();
        index.scan(Provider::Claude, &root);
        let books = index.books(|_| true);
        let q = Query {
            only_flagged: true,
            ..query()
        };
        let view = books.report(&q, &[], 0).unwrap();
        assert_eq!(view["tokens"], 26);
        assert_eq!(view["tasks"][0]["uncached"], 13);
        assert_eq!(view["tasks"][0]["errors"], 2);
        assert_eq!(view["tasks"][0]["directory"], "repo");
        assert!(!view.to_string().contains("private"));
        assert!(!view.to_string().contains("never-export"));
        assert_eq!(
            books.report(&q, &["claude".into()], 0).unwrap()["projectCount"],
            0
        );
        fs::remove_dir_all(root).unwrap();
    }
}
