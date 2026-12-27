//! Cheap local landing view. No prompt preparation or per-task JSON ledger.
use super::{Books, Query, Task, period};
use serde_json::{Value, json};

struct Example<'a> {
    task: &'a Task,
    provider: &'static str,
    amount: u64,
    session: &'a str,
}

#[derive(Default)]
struct Reason<'a> {
    count: u64,
    total: u64,
    best: Option<Example<'a>>,
}
impl<'a> Reason<'a> {
    fn add(&mut self, sample: Example<'a>) {
        self.count += 1;
        self.total = self.total.saturating_add(sample.amount);
        let rank = |s: &Example<'_>| (s.amount, s.task.uncached, s.task.at, s.task.number);
        if self.best.as_ref().is_none_or(|old| {
            rank(&sample) > rank(old)
                || (rank(&sample) == rank(old) && sample.session < old.session)
        }) {
            self.best = Some(sample);
        }
    }

    fn view(&self, kind: &str) -> Option<Value> {
        let best = self.best.as_ref()?;
        let t = best.task;
        Some(json!({
           "kind":kind,"count":self.count,"total":self.total,
           "example":{"provider":best.provider,"name":t.dir.name,
              "session":best.session,"date":t.date,"number":t.number,"at":t.at,
              "amount":best.amount,"uncached":t.uncached,"output":t.output}
        }))
    }
}

impl Books {
    pub(super) fn savings(&self, q: &Query, hidden: &[String], now: i64) -> Value {
        let in_period = period(q.days, now);
        let mut reasons: [Reason; 5] = Default::default();
        let (mut total, mut fresh, mut cache, mut output) = (0_u64, 0_u64, 0_u64, 0_u64);
        let mut count = 0;
        let mut flagged = 0;
        for (i, p) in ["codex", "claude"].into_iter().enumerate() {
            if (q.provider != "all" && q.provider != p) || hidden.iter().any(|a| a == p) {
                continue;
            }
            for log in &self.logs[i] {
                for t in log.tasks.iter().filter(|t| in_period(t)) {
                    count += 1;
                    total = total.saturating_add(t.total);
                    fresh = fresh.saturating_add(t.uncached);
                    cache = cache.saturating_add(t.cached);
                    output = output.saturating_add(t.output);
                    if !t.flagged() {
                        continue;
                    }
                    flagged += 1;
                    let [repeat, failures, large] = t.signals();
                    let a = &t.activity;
                    for (bucket, (hit, amount)) in reasons.iter_mut().zip([
                        (a.idle >= 3, u64::from(a.idle)),
                        (repeat, u64::from(a.repeat)),
                        (failures, u64::from(a.errors)),
                        (large, t.uncached),
                        (t.long_inputs >= 5, t.long_inputs),
                    ]) {
                        if hit {
                            bucket.add(Example {
                                task: t,
                                provider: p,
                                amount,
                                session: &log.session.key,
                            });
                        }
                    }
                }
            }
        }
        // Stronger signals of redundant work precede context size alone.
        let reasons = reasons
            .iter()
            .zip(["idle", "repeat", "errors", "input", "long"])
            .filter_map(|(r, k)| r.view(k))
            .collect::<Vec<_>>();
        json!({"tokens":total,"fresh":fresh,"cache":cache,"output":output,"count":count,"flagged":flagged,"reasons":reasons})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projects::{Activity, Log, directory};
    use std::sync::Arc;

    fn books() -> Books {
        let mut b = Books::default();
        for i in 0..27 {
            let mut t = Task {
                number: i + 1,
                total: 1000,
                uncached: 50,
                cached: 900,
                output: 50,
                date: "2026-12-26".into(),
                model: "private-model".into(),
                dir: Arc::new(directory("C:/private/alpha").unwrap()),
                ..Default::default()
            };
            if i == 26 {
                t.activity = Activity {
                    idle: 4,
                    repeat: 3,
                    ..Default::default()
                }
            }
            if i == 5 {
                t.activity.idle = 2
            }
            let mut log = Log::default();
            log.tasks.push(t);
            log.bind_session("codex", &format!("session-{i}"));
            b.logs[0].push(Arc::new(log));
        }
        let mut l = Log::default();
        l.tasks.push(Task {
            total: 3000,
            uncached: 2700,
            output: 300,
            activity: Activity {
                errors: 3,
                ..Default::default()
            },
            date: "2026-12-20".into(),
            ..Default::default()
        });
        l.bind_session("claude", "z");
        b.logs[1].push(Arc::new(l));
        b
    }
    #[test]
    fn example_opens_the_right_page_in_one_session_only() {
        let mut book = Books::default();
        let mut log = Log::default();
        for number in 1..=(super::super::PAGE as u32 + 3) {
            log.tasks.push(Task {
                number,
                at: Some(i64::from(number)),
                total: 1000 - u64::from(number),
                date: "2026-12-26".into(),
                dir: Arc::new(directory("C:/private/alpha").unwrap()),
                ..Default::default()
            });
        }
        log.bind_session("codex", "session");
        let dir = log.session.key.clone();
        let target = log.tasks.last().unwrap();
        let number = target.number;
        let mut q = Query {
            provider: "all".into(),
            group: crate::projects::Group::Session,
            directory: Some(dir),
            focus_task: Some((number, target.at)),
            ..Default::default()
        };
        book.logs[0].push(Arc::new(log));
        let found = book.report(&q, &[], 0).unwrap();
        assert_eq!(found["taskPage"], 1);
        assert_eq!(found["tasks"][2]["number"], number);
        assert!(!found.to_string().contains("C:/private/"));
        let hidden = book.report(&q, &["codex".into()], 0).unwrap();
        assert_eq!(hidden["taskCount"], 0);
        q.focus_task = Some((number, None));
        assert_eq!(book.report(&q, &[], 0).unwrap()["taskPage"], 0);
    }

    #[test]
    fn includes_later_pages_without_counting_a_task_twice() {
        let b = books();
        let q = Query {
            provider: "all".into(),
            savings: true,
            reveal: true,
            ..Default::default()
        };
        let v = b.report(&q, &[], 0).unwrap();
        assert_eq!(v["tokens"], 30000);
        assert_eq!(v["fresh"], 4050);
        assert_eq!(v["cache"], 24300);
        assert_eq!(v["output"], 1650);
        assert_eq!(v["count"], 28);
        assert_eq!(v["flagged"], 2);
        assert_eq!(v["reasons"].as_array().unwrap().len(), 3);
        assert_eq!(v["reasons"][0]["example"]["number"], 27);
        assert_eq!(v["reasons"][0]["total"], 4);
        assert!(!v.to_string().contains("private"));
        assert!(v.get("tasks").is_none());
    }
    #[test]
    fn periods_and_visible_providers_only() {
        let b = books();
        let mut q = Query {
            provider: "all".into(),
            savings: true,
            days: 1,
            ..Default::default()
        };
        let now = crate::datetime::millis(crate::datetime::parse("2026-12-26T05:00:00Z").unwrap());
        assert_eq!(b.report(&q, &[], now).unwrap()["tokens"], 27000);
        assert_eq!(b.report(&q, &["codex".into()], now).unwrap()["count"], 0);
        q.provider = "claude".into();
        q.days = 7;
        let v = b.report(&q, &[], now).unwrap();
        assert_eq!(v["reasons"][0]["kind"], "errors");
        assert_eq!(v["count"], 1);
        q.days = 2;
        assert!(b.report(&q, &[], now).is_err());
    }
}
