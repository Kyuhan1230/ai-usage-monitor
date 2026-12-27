//! The webview can select existing groups. Only this module can compose a
//! request. Never copy session text, model names, identifiers or labels into it.
use super::{Books, Group, Task, period};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Selection {
    group: Group,
    provider: String,
    days: u16,
    keys: Vec<String>,
    english: bool,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Metrics {
    tokens: u64,
    cache_read: u64,
    fresh_input: u64,
    output: u64,
    records: u64,
    failures: u64,
    max_identical: u32,
    waits: u64,
    empty_waits: u64,
    next_after_empty: u64,
    long_inputs: u64,
    flagged: usize,
    tasks: usize,
}
impl Metrics {
    fn include(&mut self, t: &Task) {
        self.tokens = self.tokens.saturating_add(t.total);
        self.cache_read = self.cache_read.saturating_add(t.cached);
        self.fresh_input = self.fresh_input.saturating_add(t.uncached);
        self.output = self.output.saturating_add(t.output);
        self.records = self.records.saturating_add(t.events);
        self.failures += u64::from(t.activity.errors);
        self.max_identical = self.max_identical.max(t.activity.repeat);
        self.waits += u64::from(t.activity.waits);
        self.empty_waits += u64::from(t.activity.idle);
        self.next_after_empty = self.next_after_empty.saturating_add(t.after_idle_tokens);
        self.long_inputs += t.long_inputs;
        self.flagged += usize::from(t.flagged());
        self.tasks += 1;
    }
}
struct Sample<'a> {
    task: &'a Task,
    provider: &'static str,
    session: &'a str,
}
#[derive(Default)]
struct Bucket<'a> {
    name: &'a str,
    sum: Metrics,
    sample: Vec<Sample<'a>>,
}
impl<'a> Bucket<'a> {
    fn add(&mut self, row: Sample<'a>) {
        self.sum.include(row.task);
        self.sample.push(row);
        self.sample.sort_by_key(|x| {
            (
                std::cmp::Reverse((x.task.flagged(), x.task.total, x.task.at)),
                x.task.number,
                x.session,
            )
        });
        self.sample.truncate(3);
    }
}

fn instructions(group: Group, english: bool, rows: &[String]) -> String {
    let dimension = match group {
        Group::Directory => "folder",
        Group::Project => "project",
        Group::Session => "session",
    };
    let lang = if english { "English" } else { "Korean" };
    format!(
        "{lang}. No tools. Per {dimension} give one short line: ID, likely waste and fix. Say if unclear. No cost claims.\nG: fresh cached output. Subrows are flagged samples: W empty waits, R identical calls, E errors, L inputs >=200k, I fresh/output.\n{}",
        rows.join("\n")
    )
}
fn signals(task: &Task) -> String {
    let mut signals = Vec::new();
    let [repeat, error, large] = task.signals();
    if task.activity.idle >= 3 {
        signals.push(format!("W{}", task.activity.idle));
    }
    if repeat {
        signals.push(format!("R{}", task.activity.repeat));
    }
    if error {
        signals.push(format!("E{}", task.activity.errors));
    }
    if task.long_inputs >= 5 {
        signals.push(format!("L{}", task.long_inputs));
    }
    if large {
        signals.push(format!("I{}/{}", task.uncached, task.output));
    }
    signals.join(" ")
}

pub struct Draft {
    id: u64,
    created: Instant,
    hidden: Vec<String>,
    prompt: String,
}

impl Draft {
    pub fn matches(&self, id: u64, hidden: &[String]) -> bool {
        self.id == id
            && self.created.elapsed() < Duration::from_secs(600)
            && self.hidden == hidden
            && !hidden.iter().any(|p| p == "codex")
    }

    pub fn take(draft: &mut Option<Self>, id: u64, hidden: &[String]) -> Result<String, String> {
        if !draft.as_ref().is_some_and(|d| d.matches(id, hidden)) {
            return Err("expired".into());
        }
        Ok(draft.take().unwrap().prompt)
    }
}

static SEQUENCE: AtomicU64 = AtomicU64::new(1);

impl Books {
    pub fn prepare(
        &self,
        s: Selection,
        hidden: Vec<String>,
        now: i64,
    ) -> Result<(Draft, Value), String> {
        if !matches!(s.days, 0 | 1 | 7 | 30)
            || !matches!(s.provider.as_str(), "all" | "codex" | "claude")
            || !(1..=5).contains(&s.keys.len())
            || s.keys.iter().collect::<HashSet<_>>().len() != s.keys.len()
            || s.keys.iter().any(|k| {
                !k.is_empty() && (k.len() != 24 || !k.bytes().all(|b| b.is_ascii_hexdigit()))
            })
        {
            return Err("invalid".into());
        }
        let in_period = period(s.days, now);
        let mut buckets: Vec<_> = s.keys.iter().map(|_| Bucket::default()).collect();
        for (i, provider) in ["codex", "claude"].into_iter().enumerate() {
            if hidden.iter().any(|p| p == provider)
                || (s.provider != "all" && s.provider != provider)
            {
                continue;
            }
            for log in &self.logs[i] {
                for task in log.tasks.iter().filter(|t| in_period(t)) {
                    let group = log.group(task, s.group);
                    if let Some(at) = s.keys.iter().position(|k| k == &group.key) {
                        buckets[at].name = &group.name;
                        buckets[at].add(Sample {
                            task,
                            provider,
                            session: &log.session.key,
                        });
                    }
                }
            }
        }
        let mut local = Vec::new();
        let mut send = Vec::new();
        for (i, b) in buckets.into_iter().enumerate() {
            if b.sum.tasks == 0 {
                return Err("expired".into());
            }
            let alias = format!("G{}", i + 1);
            send.push(format!(
                "{alias} {} {} {}",
                b.sum.fresh_input, b.sum.cache_read, b.sum.output
            ));
            let mut labels = Vec::new();
            for (j, row) in b.sample.iter().enumerate() {
                let mut metrics = Metrics::default();
                metrics.include(row.task);
                let id = format!("{alias}.{}", j + 1);
                if row.task.flagged() {
                    send.push(format!("{id} {} {}", row.provider, signals(row.task)));
                }
                labels.push(json!({"id":id,"at":row.task.at,"date":row.task.date,"number":row.task.number,
                    "provider":row.provider,"session":row.session.get(..6).unwrap_or_default(),"stats":metrics}));
            }

            local.push(json!({"id":alias,"name":b.name,"stats":b.sum,"tasks":labels}));
        }
        let prompt = instructions(s.group, s.english, &send);
        let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let view = json!({"id":id,"prompt":prompt,"groups":local});
        Ok((
            Draft {
                id,
                created: Instant::now(),
                hidden,
                prompt,
            },
            view,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Log, directory};
    use super::*;
    use std::sync::Arc;
    fn selection(group: Group, keys: Vec<String>) -> Selection {
        Selection {
            group,
            provider: "all".into(),
            keys,
            days: 0,
            english: false,
        }
    }
    #[test]
    fn confirmation_cannot_reuse_an_expired_or_replaced_preview() {
        let mut draft = Draft {
            id: 8,
            hidden: vec![],
            created: Instant::now(),
            prompt: String::new(),
        };
        assert!(draft.matches(8, &[]));
        assert!(!draft.matches(7, &[]));
        assert!(!draft.matches(8, &["codex".to_owned()]));
        draft.created -= Duration::from_secs(601);
        assert!(Draft::take(&mut Some(draft), 8, &[]).is_err());
    }

    #[test]
    fn private_preview_scoped_replay_and_hidden_providers() {
        let mut log = Log::default();
        let a = Arc::new(directory("C:/secret/Original").unwrap());
        let b = Arc::new(directory("C:/secret/Elsewhere").unwrap());
        log.project = Some(a.clone());
        for (dir, tokens) in [(a.clone(), 42), (b.clone(), 8)] {
            log.tasks.push(Task {
                dir,
                total: tokens,
                model: "unsafe_prompt".into(),
                date: "2026-01-02".into(),
                ..Default::default()
            });
        }
        log.bind_session("codex", "secret-file");
        let session = log.session.key.clone();
        let books = Books {
            logs: [vec![Arc::new(log)], Vec::new()],
        };
        let build = |kind, key: String| {
            books
                .prepare(selection(kind, vec![key]), vec![], 0)
                .unwrap()
        };
        let (draft, json) = build(Group::Project, a.key.clone());
        assert_eq!(json["groups"][0]["stats"]["tokens"], 50);
        assert_eq!(
            build(Group::Session, session.clone()).1["groups"][0]["stats"]["tokens"],
            50
        );
        assert_eq!(
            build(Group::Directory, b.key.clone()).1["groups"][0]["stats"]["tokens"],
            8
        );
        for secret in [
            session.as_str(),
            "secret",
            "Original",
            "Elsewhere",
            "unsafe_prompt",
            "2026-01-02",
            a.key.as_str(),
        ] {
            assert!(!draft.prompt.contains(secret));
        }
        let id = draft.id;
        let mut slot = Some(draft);
        assert!(Draft::take(&mut slot, id + 1, &[]).is_err());
        assert!(Draft::take(&mut slot, id, &["codex".into()]).is_err());
        assert!(Draft::take(&mut slot, id, &[]).is_ok());
        assert!(Draft::take(&mut slot, id, &[]).is_err());
        for keys in [
            vec![],
            vec!["injected".into()],
            vec![a.key.clone(), a.key.clone()],
            vec![a.key.clone(); 6],
        ] {
            assert!(
                books
                    .prepare(selection(Group::Project, keys), vec![], 0)
                    .is_err()
            );
        }
        assert!(
            books
                .prepare(
                    selection(Group::Session, vec![session]),
                    vec!["codex".into()],
                    0
                )
                .is_err()
        );
        assert!(serde_json::from_value::<Selection>(json!({"group":"project","provider":"all","days":0,"keys":[""],"english":true,"prompt":"override"})).is_err());
    }
}
