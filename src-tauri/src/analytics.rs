use crate::usage::UsageRow;
use regex::Regex;
use serde_json::{Value, json};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::LazyLock;

const HOUR_MS: i64 = 60 * 60 * 1000;
const DAY_MS: i64 = 24 * HOUR_MS;
pub const STATUS_FRESHNESS_MS: i64 = 10 * 60 * 1000;

#[derive(Clone, Copy)]
struct Price {
    input: f64,
    cached: f64,
    cache_write: f64,
    output: f64,
}

fn round(value: f64, digits: i32) -> f64 {
    let scale = 10_f64.powi(digits);
    (value * scale).round() / scale
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.retain(|value| value.is_finite());
    values.sort_by(|left, right| left.partial_cmp(right).unwrap_or(Ordering::Equal));
    if values.is_empty() {
        return None;
    }
    let middle = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[middle]
    } else {
        (values[middle - 1] + values[middle]) / 2.0
    })
}

fn price(provider: &str, model: &str) -> Option<Price> {
    let model = model.to_ascii_lowercase();
    let value = match provider {
        "codex" if model.starts_with("gpt-5.6-sol") => Price {
            input: 5.0,
            cached: 0.5,
            cache_write: 6.25,
            output: 30.0,
        },
        "codex" if model.starts_with("gpt-5.5") => Price {
            input: 5.0,
            cached: 0.5,
            cache_write: 5.0,
            output: 30.0,
        },
        "codex" if model.starts_with("gpt-5.6-terra") => Price {
            input: 2.5,
            cached: 0.25,
            cache_write: 3.125,
            output: 15.0,
        },
        "codex"
            if model.starts_with("gpt-5.4")
                && !model.contains("mini")
                && !model.contains("nano") =>
        {
            Price {
                input: 2.5,
                cached: 0.25,
                cache_write: 2.5,
                output: 15.0,
            }
        }
        "codex" if model.starts_with("gpt-5.6-luna") => Price {
            input: 1.0,
            cached: 0.1,
            cache_write: 1.25,
            output: 6.0,
        },
        "codex" if model.starts_with("gpt-5.4-mini") => Price {
            input: 0.75,
            cached: 0.075,
            cache_write: 0.75,
            output: 4.5,
        },
        "codex" if model.starts_with("gpt-5.4-nano") => Price {
            input: 0.2,
            cached: 0.02,
            cache_write: 0.2,
            output: 1.25,
        },
        "codex" if model.starts_with("gpt-5.3-codex") || model.starts_with("gpt-5.2-codex") => {
            Price {
                input: 1.75,
                cached: 0.175,
                cache_write: 1.75,
                output: 14.0,
            }
        }
        "codex" if model.starts_with("gpt-5.1-codex") || model.starts_with("gpt-5-codex") => {
            Price {
                input: 1.25,
                cached: 0.125,
                cache_write: 1.25,
                output: 10.0,
            }
        }
        "codex" if model.starts_with("gpt-5-mini") => Price {
            input: 0.25,
            cached: 0.025,
            cache_write: 0.25,
            output: 2.0,
        },
        "codex" if model.starts_with("codex-mini-latest") => Price {
            input: 1.5,
            cached: 0.375,
            cache_write: 1.5,
            output: 6.0,
        },
        // 세대 표기가 바뀌어도 같은 등급이면 그 등급 단가로 계산한다.
        // `opus-4`만 보던 탓에 `claude-opus-5` 사용량이 비용에서 통째로 빠졌다.
        "claude" if model.contains("opus") => Price {
            input: 5.0,
            cached: 0.5,
            cache_write: 6.25,
            output: 25.0,
        },
        "claude" if model.contains("sonnet-5") || model.contains("sonnet_5") => Price {
            input: 2.0,
            cached: 0.2,
            cache_write: 2.5,
            output: 10.0,
        },
        "claude" if model.contains("sonnet-4") || model.contains("sonnet_4") => Price {
            input: 3.0,
            cached: 0.3,
            cache_write: 3.75,
            output: 15.0,
        },
        "claude" if model.contains("haiku-4-5") || model.contains("haiku-4.5") => Price {
            input: 1.0,
            cached: 0.1,
            cache_write: 1.25,
            output: 5.0,
        },
        "claude" if model.contains("haiku-3-5") || model.contains("haiku-3.5") => Price {
            input: 0.8,
            cached: 0.08,
            cache_write: 1.0,
            output: 4.0,
        },
        // 등급은 알지만 세대가 새로 나온 경우 가장 최근에 확인된 같은 등급 단가로 계산한다.
        "claude" if model.contains("sonnet") => Price {
            input: 2.0,
            cached: 0.2,
            cache_write: 2.5,
            output: 10.0,
        },
        "claude" if model.contains("haiku") => Price {
            input: 1.0,
            cached: 0.1,
            cache_write: 1.25,
            output: 5.0,
        },
        // 단가를 확인하지 못한 등급은 추정하지 않는다. 대신 미집계 모델로 노출한다.
        _ => return None,
    };
    Some(value)
}

fn alternative(provider: &str) -> (&'static str, Price) {
    if provider == "codex" {
        (
            "gpt-5.6-luna",
            Price {
                input: 1.0,
                cached: 0.1,
                cache_write: 1.25,
                output: 6.0,
            },
        )
    } else {
        (
            "claude-haiku-4.5",
            Price {
                input: 1.0,
                cached: 0.1,
                cache_write: 1.25,
                output: 5.0,
            },
        )
    }
}

fn row_cost(row: &UsageRow, price: Price) -> f64 {
    let input = row.input_tokens as f64;
    let cached = row.cached_input_tokens as f64;
    let uncached = if row.provider == "codex" {
        (input - cached).max(0.0)
    } else {
        input
    };
    (uncached * price.input
        + cached * price.cached
        + row.cache_creation_input_tokens as f64 * price.cache_write
        + row.output_tokens as f64 * price.output)
        / 1_000_000.0
}

fn local_date(now_ms: i64, day_offset: i64) -> String {
    crate::datetime::from_millis(now_ms.saturating_add(day_offset.saturating_mul(DAY_MS)))
        .and_then(|t| t.checked_to_offset(crate::datetime::KST))
        .map_or_else(|| "unknown".to_string(), |t| t.date().to_string())
}

fn usage_total(rows: &[UsageRow], provider: Option<&str>, dates: &HashSet<String>) -> u64 {
    rows.iter()
        .filter(|row| {
            provider.is_none_or(|value| row.provider == value) && dates.contains(&row.date)
        })
        .map(|row| row.total_tokens)
        .fold(0, u64::saturating_add)
}

fn delta_percent(current: u64, previous: u64) -> Value {
    if previous == 0 {
        Value::Null
    } else {
        json!(round(
            ((current as f64 - previous as f64) / previous as f64) * 100.0,
            1
        ))
    }
}

fn comparison(rows: &[UsageRow], provider: Option<&str>, now_ms: i64) -> Value {
    let today = HashSet::from([local_date(now_ms, 0)]);
    let yesterday = HashSet::from([local_date(now_ms, -1)]);
    let current_week = (0..7)
        .map(|index| local_date(now_ms, -index))
        .collect::<HashSet<_>>();
    let previous_week = (7..14)
        .map(|index| local_date(now_ms, -index))
        .collect::<HashSet<_>>();
    let today_tokens = usage_total(rows, provider, &today);
    let yesterday_tokens = usage_total(rows, provider, &yesterday);
    let current = usage_total(rows, provider, &current_week);
    let previous = usage_total(rows, provider, &previous_week);
    json!({
        "todayTokens": today_tokens,
        "yesterdayTokens": yesterday_tokens,
        "dayOverDayPercent": delta_percent(today_tokens, yesterday_tokens),
        "currentSevenDaysTokens": current,
        "previousSevenDaysTokens": previous,
        "weekOverWeekPercent": delta_percent(current, previous)
    })
}

#[derive(Clone)]
struct Sample {
    captured_ms: i64,
    remaining: f64,
    limit: Value,
}

fn provider_from_status(status: &Value) -> Option<&'static str> {
    let source = status
        .get("source")
        .or_else(|| status.get("capture_method"))
        .and_then(Value::as_str)?
        .to_ascii_lowercase();
    if source.contains("claude") {
        Some("claude")
    } else if source.contains("codex") {
        Some("codex")
    } else {
        None
    }
}

// Store only measurements needed by the forecast. Never retain raw records,
// messages, prompts, or arbitrary fields from the local history files.
#[derive(Default)]
pub struct LimitHistory {
    files: Vec<crate::storage::HistoryFile>,
    visible: [bool; 2],
    count: usize,
    series: std::collections::HashMap<(&'static str, &'static str), Vec<(i64, f64)>>,
}

impl LimitHistory {
    fn push(&mut self, status: &Value) {
        let Some(provider) = provider_from_status(status) else {
            return;
        };
        if !self.visible[usize::from(provider == "claude")] {
            return;
        }
        self.count += 1;
        let Some(time) = crate::collector::captured_ms(status) else {
            return;
        };
        let Some(limits) = status.get("limits").and_then(Value::as_array) else {
            return;
        };
        let kinds: &[&str] = if provider == "codex" {
            &["five_hour", "weekly", "monthly"]
        } else {
            &["five_hour", "seven_day"]
        };
        for &kind in kinds {
            if let Some(remaining) = limits
                .iter()
                .find(|limit| limit["type"] == kind)
                .and_then(|limit| limit["remaining_percent"].as_f64())
                .filter(|value| (0.0..=100.0).contains(value))
            {
                self.series
                    .entry((provider, kind))
                    .or_default()
                    .push((time, remaining));
            }
        }
    }

    fn finish(&mut self) {
        for points in self.series.values_mut() {
            points.sort_by_key(|p| p.0);
            points.dedup_by_key(|p| p.0);
        }
    }

    pub fn refresh(&mut self, root: &std::path::Path, visible: [bool; 2], force: bool) {
        let files = crate::storage::history_files(root, 30);
        if !force && files == self.files && visible == self.visible {
            return;
        }
        *self = Self {
            visible,
            ..Self::default()
        };
        for file in &files {
            for record in crate::storage::read_json_lines(&file.path) {
                self.push(&record);
            }
        }
        self.files = files;
        self.finish();
    }
}

fn samples(
    history: &LimitHistory,
    current: Option<&Value>,
    provider: &str,
    kind: &str,
) -> Vec<Sample> {
    // The history log intentionally skips repeated percentages. A current
    // reading anchors each series without duplicating rows on disk.
    let sample = |status: &Value| {
        let limit = status
            .get("limits")?
            .as_array()?
            .iter()
            .find(|limit| limit["type"] == kind)?;
        let remaining = limit.get("remaining_percent")?.as_f64()?;
        if !(0.0..=100.0).contains(&remaining) {
            return None;
        }
        Some(Sample {
            captured_ms: crate::collector::captured_ms(status)?,
            remaining,
            limit: limit.clone(),
        })
    };
    let Some(latest) = current
        .filter(|s| s["parse_status"] == "ok")
        .and_then(sample)
    else {
        return Vec::new();
    };
    let mut result = history
        .series
        .get(&(provider, kind))
        .into_iter()
        .flatten()
        .take_while(|p| p.0 < latest.captured_ms)
        .map(|&(captured_ms, remaining)| Sample {
            captured_ms,
            remaining,
            limit: Value::Null,
        })
        .collect::<Vec<_>>();
    result.push(latest);
    result
}

fn current_cycle(samples: &[Sample]) -> Vec<Sample> {
    let mut start = 0;
    for index in 1..samples.len() {
        if samples[index].remaining - samples[index - 1].remaining >= 5.0 {
            start = index;
        }
    }
    samples[start..].to_vec()
}

fn forecast_window_ms(limit: &Value) -> i64 {
    let is_short_window = limit
        .get("window_duration_mins")
        .and_then(Value::as_i64)
        .is_some_and(|minutes| minutes <= 6 * 60)
        || limit.get("type").and_then(Value::as_str) == Some("five_hour");
    if is_short_window {
        HOUR_MS / 2
    } else {
        2 * HOUR_MS
    }
}

fn aggregated_rates(samples: &[Sample], minimum_span_ms: i64) -> Vec<f64> {
    if samples.len() < 2 {
        return Vec::new();
    }
    let mut rates = Vec::new();
    let mut start = 0;
    for end in 1..samples.len() {
        let elapsed_ms = samples[end].captured_ms - samples[start].captured_ms;
        if elapsed_ms < minimum_span_ms {
            continue;
        }
        let hours = elapsed_ms as f64 / HOUR_MS as f64;
        let depleted = (samples[start].remaining - samples[end].remaining).max(0.0);
        rates.push(depleted / hours);
        start = end;
    }
    rates
}

// Resolve a yearless provider timestamp relative to the sample, even when the
// app next opens months later. Never roll an old reset into the current cycle.
pub(crate) fn reset_at(limit: &Value, captured_ms: i64) -> Option<i64> {
    if let Some(epoch) = limit
        .get("resets_at")
        .and_then(Value::as_i64)
        .filter(|value| *value > 0)
    {
        let ms = epoch.checked_mul(1000)?;
        return crate::datetime::from_millis(ms).map(|_| ms);
    }
    let text = limit.get("reset_text").and_then(Value::as_str)?;
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)resets?\s+(\d{1,2})/(\d{1,2})\s+(\d{1,2}):(\d{2})").unwrap()
    });
    let captures = PATTERN.captures(text)?;
    let now = crate::datetime::from_millis(captured_ms)?.checked_to_offset(crate::datetime::KST)?;
    let month = time::Month::try_from(captures.get(1)?.as_str().parse::<u8>().ok()?).ok()?;
    let day = captures.get(2)?.as_str().parse().ok()?;
    let hour = captures.get(3)?.as_str().parse().ok()?;
    let minute = captures.get(4)?.as_str().parse().ok()?;
    let candidate = |year| {
        let local = time::Date::from_calendar_date(year, month, day)
            .ok()?
            .with_hms(hour, minute, 0)
            .ok()?;
        Some(crate::datetime::millis(
            local.assume_offset(crate::datetime::KST),
        ))
    };
    let first = candidate(now.year())?;
    if first < captured_ms - DAY_MS {
        candidate(now.year() + 1)
    } else {
        Some(first)
    }
}

fn iso(timestamp_ms: i64) -> String {
    crate::datetime::from_millis(timestamp_ms)
        .and_then(|t| t.replace_nanosecond(0).ok())
        .map(crate::datetime::iso)
        .unwrap_or_default()
}

fn analyze_limit(values: &[Sample], now_ms: i64) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    let cycle = current_cycle(values);
    let latest = cycle.last().expect("non-empty cycle");
    let reset = reset_at(&latest.limit, latest.captured_ms);
    if !(0..=STATUS_FRESHNESS_MS).contains(&(now_ms - latest.captured_ms))
        || reset.is_some_and(|time| time <= now_ms)
    {
        return Value::Null;
    }
    let elapsed_hours = if cycle.len() >= 2 {
        (latest.captured_ms - cycle[0].captured_ms) as f64 / HOUR_MS as f64
    } else {
        0.0
    };
    let depleted = (cycle[0].remaining - latest.remaining).max(0.0);
    let depletion_events = cycle
        .windows(2)
        .filter(|pair| pair[0].remaining > pair[1].remaining)
        .count();
    let rate = (elapsed_hours >= 1.0 / 12.0 && depleted > 0.0).then_some(depleted / elapsed_hours);
    let exhaustion = rate.map(|rate| {
        latest
            .captured_ms
            .saturating_add((latest.remaining / rate * HOUR_MS as f64) as i64)
    });
    let interval_rates = aggregated_rates(&cycle, forecast_window_ms(&latest.limit));
    let variability = rate.and_then(|center| {
        (interval_rates.len() >= 2).then(|| {
            let mad = median(
                interval_rates
                    .iter()
                    .map(|value| (value - center).abs())
                    .collect(),
            )
            .unwrap_or(0.0);
            round((mad / center) * 100.0, 0)
        })
    });
    let forecast_spread_percent = variability.map(|value| {
        round(
            (value / (interval_rates.len() as f64).sqrt()).clamp(10.0, 50.0),
            0,
        )
    });
    let exhaustion_range = rate.and_then(|center| {
        let spread = forecast_spread_percent? / 100.0;
        let fast_rate = center * (1.0 + spread);
        let slow_rate = (center * (1.0 - spread)).max(center * 0.1);
        Some((
            latest
                .captured_ms
                .saturating_add((latest.remaining / fast_rate * HOUR_MS as f64) as i64),
            latest
                .captured_ms
                .saturating_add((latest.remaining / slow_rate * HOUR_MS as f64) as i64),
        ))
    });
    let forecast_status = match exhaustion_range.zip(reset) {
        Some(((_, latest), reset)) if latest < reset => "risk",
        Some(((earliest, _), reset)) if earliest >= reset => "safe",
        Some(_) => "unknown",
        None => "unknown",
    };
    let will_exhaust_before_reset = match forecast_status {
        "risk" => Some(true),
        "safe" => Some(false),
        _ => None,
    };
    let hours_until_reset = reset
        .filter(|reset| *reset > latest.captured_ms)
        .map(|reset| (reset - latest.captured_ms) as f64 / HOUR_MS as f64);
    let safe_rate = hours_until_reset.map(|hours| latest.remaining / hours);
    let required_reduction = rate.zip(safe_rate).map(|(current, safe)| {
        if current <= 0.0 {
            0.0
        } else {
            ((1.0 - safe / current) * 100.0).clamp(0.0, 100.0)
        }
    });
    let confidence = if elapsed_hours >= 6.0
        && depletion_events >= 5
        && interval_rates.len() >= 5
        && forecast_spread_percent.is_some_and(|value| value <= 25.0)
    {
        "high"
    } else if elapsed_hours >= 2.0
        && depletion_events >= 2
        && interval_rates.len() >= 3
        && forecast_spread_percent.is_some_and(|value| value <= 50.0)
    {
        "medium"
    } else {
        "low"
    };
    json!({
        "remainingPercent": round(latest.remaining, 0),
        "sourceCapturedAt": iso(latest.captured_ms),
        "staleAfterMs": STATUS_FRESHNESS_MS,
        "sampleCount": cycle.len(),
        "observedHours": round(elapsed_hours, 1),
        "observedIntervalCount": interval_rates.len(),
        "depletionEventCount": depletion_events,
        "depletionRatePercentPerHour": rate.map(|value| round(value, 2)),
        "currentRatePercentPerHour": rate.map(|value| round(value, 2)),
        "safeRatePercentPerHour": safe_rate.map(|value| round(value, 2)),
        "requiredReductionPercent": required_reduction.map(|value| round(value, 1)),
        "reductionMethod": "remaining_over_hours_until_reset_vs_cycle_average",
        "expectedExhaustionAt": exhaustion.map(iso),
        "expectedExhaustionEarliestAt": exhaustion_range.map(|value| iso(value.0)),
        "expectedExhaustionLatestAt": exhaustion_range.map(|value| iso(value.1)),
        "rateVariabilityPercent": variability,
        "forecastSpreadPercent": forecast_spread_percent,
        "forecastMethod": "cycle_average_with_aggregated_window_mad_error",
        "resetAt": reset.map(iso),
        "willExhaustBeforeReset": will_exhaust_before_reset,
        "forecastStatus": forecast_status,
        "confidence": confidence,
        "anomaly": {"detected": false}
    })
}

fn usage_anomaly(rows: &[UsageRow], provider: &str, now_ms: i64) -> Value {
    let today = usage_total(
        rows,
        Some(provider),
        &HashSet::from([local_date(now_ms, 0)]),
    );
    let previous = (1..=7)
        .map(|index| {
            usage_total(
                rows,
                Some(provider),
                &HashSet::from([local_date(now_ms, -index)]),
            )
        })
        .filter(|value| *value > 0)
        .map(|value| value as f64)
        .collect::<Vec<_>>();
    let Some(baseline) = median(previous.clone()) else {
        return json!({"detected": false, "reason": "insufficient_history"});
    };
    if previous.len() < 3 {
        return json!({"detected": false, "reason": "insufficient_history"});
    }
    let mad = median(
        previous
            .iter()
            .map(|value| (value - baseline).abs())
            .collect(),
    )
    .unwrap_or(0.0);
    let threshold = (baseline * 1.8).max(baseline + 3.0 * mad);
    if today >= 10_000 && today as f64 > threshold {
        json!({
            "detected": true,
            "date": local_date(now_ms, 0),
            "todayTokens": today,
            "baselineDailyTokens": round(baseline, 0),
            "multiplier": round(today as f64 / baseline, 1)
        })
    } else {
        json!({"detected": false})
    }
}

fn provider_cost(rows: &[UsageRow], provider: &str, today: &str) -> Value {
    let provider_rows = rows
        .iter()
        .filter(|row| row.provider == provider && row.date == today)
        .collect::<Vec<_>>();
    let total_tokens = provider_rows
        .iter()
        .map(|row| row.total_tokens)
        .fold(0, u64::saturating_add);
    // 가격표에 없는 모델도 감속 안내의 기준이 되어야 하므로 토큰 기준 주력 모델을 따로 고른다.
    let mut heaviest: Option<(&str, u64)> = None;
    for row in &provider_rows {
        if heaviest.is_none_or(|(_, tokens)| row.total_tokens > tokens) {
            heaviest = Some((row.model.as_str(), row.total_tokens));
        }
    }
    let mut priced_tokens = 0_u64;
    let mut cost = 0.0;
    let mut primary: Option<(&UsageRow, f64)> = None;
    // 단가를 모르는 모델은 비용에서 조용히 사라지므로 이름을 남겨 화면이 알릴 수 있게 한다.
    let mut unpriced = Vec::<String>::new();
    for row in provider_rows {
        let Some(price) = price(provider, &row.model) else {
            if row.total_tokens > 0 && !unpriced.iter().any(|name| name == &row.model) {
                unpriced.push(row.model.clone());
            }
            continue;
        };
        let value = row_cost(row, price);
        cost += value;
        priced_tokens = priced_tokens.saturating_add(row.total_tokens);
        if primary.is_none_or(|(_, current)| value > current) {
            primary = Some((row, value));
        }
    }
    let savings = primary.and_then(|(row, current)| {
        let (alternative_model, alternative_price) = alternative(provider);
        let alternative_cost = row_cost(row, alternative_price);
        (current > alternative_cost).then(|| {
            json!({
                "fromModel": row.model,
                "toModel": alternative_model,
                "estimatedUsd": round(current - alternative_cost, 4),
                "percent": round(((current - alternative_cost) / current) * 100.0, 1),
                "scope": "today_primary_model_same_tokens"
            })
        })
    });
    json!({
        "estimatedUsd": round(cost, 4),
        "totalTokens": total_tokens,
        "pricedTokens": priced_tokens,
        "coveragePercent": (total_tokens > 0).then(|| round(priced_tokens as f64 / total_tokens as f64 * 100.0, 1)),
        "primaryModel": heaviest.map(|(model, _)| model),
        "unpricedModels": unpriced,
        "savings": savings
    })
}

/// 한도가 빠듯할 때 권할 한 단계 아래 모델 등급이다.
/// 한 번에 최저가로 내리지 않고 Fable → Opus → Sonnet → Haiku 순으로 한 칸씩 낮춘다.
fn lower_tier_model(provider: &str, model: &str) -> Option<&'static str> {
    let model = model.to_ascii_lowercase();
    if provider == "claude" {
        return if model.contains("fable") {
            Some("Opus")
        } else if model.contains("opus") {
            Some("Sonnet")
        } else if model.contains("sonnet") {
            Some("Haiku")
        } else {
            None
        };
    }
    // Codex는 등급 이름이 일정하지 않으므로 가격표의 출력 단가로 한 칸 아래를 고른다.
    let output = price(provider, &model)?.output;
    if output >= 30.0 {
        Some("GPT-5.6 Terra")
    } else if output >= 14.0 {
        Some("GPT-5.6 Luna")
    } else if output >= 6.0 {
        Some("GPT-5.4 mini")
    } else if output > 1.25 {
        Some("GPT-5.4 nano")
    } else {
        None
    }
}

/// 다른 공급자로 작업을 나누라고 권해도 되는지 본다.
/// 연결돼 있고 모든 한도에 절반 이상 여유가 있을 때만 참이다.
fn has_headroom(providers: &Value, provider: &str) -> bool {
    let Some(limits) = providers
        .get(provider)
        .and_then(|value| value.get("limits"))
        .and_then(Value::as_object)
    else {
        return false;
    };
    let mut seen = false;
    for limit in limits.values() {
        let Some(remaining) = limit.get("remainingPercent").and_then(Value::as_f64) else {
            continue;
        };
        seen = true;
        if remaining <= 50.0 {
            return false;
        }
    }
    seen
}

/// 한도 압박 상황에서 실제로 할 수 있는 행동을 문장으로 만든다.
fn relief_advice(providers: &Value, costs: &Value, provider: &str) -> String {
    let other = if provider == "codex" {
        "claude"
    } else {
        "codex"
    };
    let tier = costs
        .get("providers")
        .and_then(|value| value.get(provider))
        .and_then(|value| value.get("primaryModel"))
        .and_then(Value::as_str)
        .and_then(|model| lower_tier_model(provider, model));
    let mut advice = match tier {
        Some(tier) => format!("모델을 {tier}로 낮추고 reasoning effort도 한 단계 내리세요."),
        None => "reasoning effort를 한 단계 내리고 큰 작업은 나눠서 진행하세요.".to_string(),
    };
    if has_headroom(providers, other) {
        advice.push_str(&format!(
            " 남은 큰 작업은 여유가 있는 {}로 나누세요.",
            provider_label(other)
        ));
    }
    advice
}

/// 한도를 모두 쓴 뒤에는 감속이 아니라 중단과 리셋 대기를 안내한다.
fn exhausted_advice(providers: &Value, provider: &str) -> String {
    let other = if provider == "codex" {
        "claude"
    } else {
        "codex"
    };
    let mut advice = format!(
        "리셋 전까지 {}의 새 작업을 멈추세요.",
        provider_label(provider)
    );
    if has_headroom(providers, other) {
        advice.push_str(&format!(
            " 남은 작업은 여유가 있는 {}로 나누세요.",
            provider_label(other)
        ));
    }
    advice
}

fn provider_label(provider: &str) -> &'static str {
    if provider == "codex" {
        "Codex"
    } else {
        "Claude"
    }
}

fn limit_label(kind: &str) -> &'static str {
    match kind {
        "five_hour" => "5시간",
        "weekly" | "seven_day" => "주간",
        "monthly" => "월간",
        _ => "사용량",
    }
}

const RECOMMENDATION_LIMIT: usize = 5;

/// 권장 문구 하나와 그 문구를 정렬하는 데 필요한 값을 함께 들고 다닌다.
/// 정렬이 공급자 순회 순서에 의존하지 않게 하려고 비교값을 문구 생성 시점에 보관한다.
struct Suggestion {
    priority: u8,
    /// 한도 기반 문구는 남은 비율, 한도와 무관한 문구는 `f64::INFINITY`로 두어 같은 우선순위 안에서 동률로 만든다.
    remaining: f64,
    today_tokens: u64,
    provider: &'static str,
    value: Value,
}

/// 우선순위 → 남은 한도 비율 오름차순 → 오늘 토큰 사용량 내림차순 → 공급자 이름 사전순.
/// 마지막 단계는 결과를 결정적으로 만들기 위한 것이며 공급자 선호를 담지 않는다.
fn suggestion_order(left: &Suggestion, right: &Suggestion) -> Ordering {
    left.priority
        .cmp(&right.priority)
        .then_with(|| left.remaining.total_cmp(&right.remaining))
        .then_with(|| right.today_tokens.cmp(&left.today_tokens))
        .then_with(|| left.provider.cmp(right.provider))
}

/// 상위 문구만 남기되, 문구가 있는 공급자의 최상위 문구는 잘려 나가지 않게 한다.
fn select_recommendations(mut sorted: Vec<Suggestion>) -> Vec<Suggestion> {
    if sorted.len() <= RECOMMENDATION_LIMIT {
        return sorted;
    }
    let mut selected = Vec::with_capacity(RECOMMENDATION_LIMIT);
    for provider in ["codex", "claude"] {
        if let Some(index) = sorted.iter().position(|item| item.provider == provider) {
            selected.push(sorted.remove(index));
        }
    }
    for item in sorted {
        if selected.len() >= RECOMMENDATION_LIMIT {
            break;
        }
        selected.push(item);
    }
    selected.sort_by(suggestion_order);
    selected
}

fn recommendations(providers: &Value, costs: &Value, anomalies: &Value) -> Vec<Value> {
    let mut result = Vec::<Suggestion>::new();
    for provider in ["codex", "claude"] {
        let today_tokens = costs
            .get("providers")
            .and_then(|value| value.get(provider))
            .and_then(|value| value.get("totalTokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if let Some(limits) = providers
            .get(provider)
            .and_then(|value| value.get("limits"))
            .and_then(Value::as_object)
        {
            for (kind, limit) in limits {
                if limit.is_null() {
                    continue;
                }
                let remaining = limit
                    .get("remainingPercent")
                    .and_then(Value::as_f64)
                    .unwrap_or(100.0);
                if remaining <= 0.0 {
                    result.push(Suggestion {
                        priority: 0,
                        remaining,
                        today_tokens,
                        provider,
                        value: json!({
                            "priority": "critical", "provider": provider, "reason": "limit_exhausted",
                            "action": format!("{} {} 한도를 모두 사용했습니다. {}", provider_label(provider), limit_label(kind), exhausted_advice(providers, provider))
                        }),
                    });
                } else if remaining <= 10.0 {
                    result.push(Suggestion {
                        priority: 0,
                        remaining,
                        today_tokens,
                        provider,
                        value: json!({
                            "priority": "critical", "provider": provider, "reason": "critical_limit",
                            "action": format!("{} {} 한도가 {}% 남았습니다. {}", provider_label(provider), limit_label(kind), remaining as i64, relief_advice(providers, costs, provider))
                        }),
                    });
                } else if remaining <= 25.0 {
                    // 경고 임계값(25%)에는 대응하는 권장 문구가 없어 다른 공급자의 info 문구가
                    // 우선 문구 자리를 차지했다. 경고가 뜨는 조건에는 항상 할 일이 있어야 한다.
                    result.push(Suggestion {
                        priority: 1,
                        remaining,
                        today_tokens,
                        provider,
                        value: json!({
                            "priority": "warning", "provider": provider, "reason": "threshold_warning",
                            "action": format!("{} {} 한도가 {}% 남았습니다. {}", provider_label(provider), limit_label(kind), remaining as i64, relief_advice(providers, costs, provider))
                        }),
                    });
                } else if limit.get("forecastStatus").and_then(Value::as_str) == Some("risk")
                    && limit.get("confidence").and_then(Value::as_str) != Some("low")
                    && let Some(reduction) = limit
                        .get("requiredReductionPercent")
                        .and_then(Value::as_f64)
                {
                    let rounded = (reduction / 5.0).ceil() as i64 * 5;
                    result.push(Suggestion {
                        priority: 1,
                        remaining,
                        today_tokens,
                        provider,
                        value: json!({
                            "priority": "warning", "provider": provider, "reason": "forecast_before_reset",
                            "action": format!("{} {} 사용 속도를 약 {}% 낮추면 다음 리셋까지 한도를 유지할 가능성이 커집니다.", provider_label(provider), limit_label(kind), rounded)
                        }),
                    });
                }
            }
        }
        if anomalies
            .get(provider)
            .and_then(|value| value.get("detected"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            let multiplier = anomalies[provider]["multiplier"].as_f64().unwrap_or(0.0);
            result.push(Suggestion {
                priority: 1,
                remaining: f64::INFINITY,
                today_tokens,
                provider,
                value: json!({
                    "priority": "warning", "provider": provider, "reason": "token_spike",
                    "action": format!("{} 오늘 토큰 사용량이 최근 중앙값의 {}배입니다. 자동 반복 작업과 큰 컨텍스트 입력을 점검하세요.", provider_label(provider), multiplier)
                }),
            });
        }
        if let Some(savings) = costs
            .get("providers")
            .and_then(|value| value.get(provider))
            .and_then(|value| value.get("savings"))
            .filter(|value| !value.is_null())
        {
            let percent = savings
                .get("percent")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            let amount = savings
                .get("estimatedUsd")
                .and_then(Value::as_f64)
                .unwrap_or(0.0);
            if percent >= 20.0 && amount >= 0.01 {
                // 대체 모델은 `alternative`가 같은 공급자 안에서 고른다. 문장도 공급자 전환으로 읽히지 않게 대상을 먼저 밝힌다.
                result.push(Suggestion {
                    priority: 2,
                    remaining: f64::INFINITY,
                    today_tokens,
                    provider,
                    value: json!({
                        "priority": "info", "provider": provider, "reason": "model_savings",
                        "action": format!("{}의 단순 작업을 {}로 보내면 같은 토큰 기준 오늘 약 ${:.2} ({}%)를 절약할 수 있습니다.", provider_label(provider), savings["toModel"].as_str().unwrap_or("저비용 모델"), amount, percent)
                    }),
                });
            }
        }
    }
    if result.is_empty() {
        let has_forecast = ["codex", "claude"].iter().any(|&provider| {
            providers[provider]["limits"]
                .as_object()
                .is_some_and(|limits| {
                    limits
                        .values()
                        .any(|limit| limit["forecastStatus"] == "safe")
                })
        });
        if !has_forecast {
            return vec![json!({
                "priority":"info", "provider":Value::Null, "reason":"pending",
                "action":"잔여량 변화가 확인되면 고갈 시점을 계산할 수 있습니다"
            })];
        }
        return vec![json!({
            "priority": "ok", "provider": Value::Null, "reason": "healthy",
            "action": "현재 속도라면 다음 리셋까지 한도를 유지할 가능성이 큽니다. 작업량이 달라지면 다시 확인하세요."
        })];
    }
    result.sort_by(suggestion_order);
    select_recommendations(result)
        .into_iter()
        .map(|item| item.value)
        .collect()
}

// The window can stay open across a reset without any new provider events.
// Only expire the view. Never edit history or token totals on a read.
pub(crate) fn expire_forecasts(report: &mut Value, now_ms: i64) {
    let mut expired = Vec::new();
    for provider in ["codex", "claude"] {
        let Some(limits) = report
            .get_mut("providers")
            .and_then(|p| p.get_mut(provider))
            .and_then(|p| p.get_mut("limits"))
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        for (kind, analysis) in limits {
            if analysis.is_null() {
                continue;
            }
            let time = |key: &str| {
                analysis
                    .get(key)?
                    .as_str()
                    .and_then(crate::datetime::parse)
                    .map(crate::datetime::millis)
            };
            let valid = time("sourceCapturedAt")
                .is_some_and(|stamp| (0..=STATUS_FRESHNESS_MS).contains(&(now_ms - stamp)));
            if !valid || time("resetAt").is_some_and(|t| t <= now_ms) {
                *analysis = Value::Null;
                expired.push((provider, kind.clone()));
            }
        }
    }
    if expired.is_empty() {
        return;
    }
    if let Some(alerts) = report.get_mut("alerts").and_then(Value::as_array_mut) {
        alerts.retain(|a| {
            !expired
                .iter()
                .any(|(provider, kind)| a["provider"] == *provider && a["limitType"] == *kind)
        });
    }
    report["recommendations"] = Value::Array(recommendations(
        &report["providers"],
        &report["costs"],
        &report["anomalies"],
    ));
}

pub fn build_analytics(
    history: &LimitHistory,
    current: &[&Value],
    rows: &[UsageRow],
    now_ms: i64,
) -> Value {
    let mut alerts = Vec::new();
    let mut provider_map = serde_json::Map::new();
    for provider in ["codex", "claude"] {
        let types: &[&str] = if provider == "codex" {
            &["five_hour", "weekly", "monthly"]
        } else {
            &["five_hour", "seven_day"]
        };
        let mut limits = serde_json::Map::new();
        let status = current
            .iter()
            .copied()
            .find(|s| provider_from_status(s) == Some(provider));
        for kind in types {
            let analysis = analyze_limit(&samples(history, status, provider, kind), now_ms);
            if !analysis.is_null() {
                let remaining = analysis
                    .get("remainingPercent")
                    .and_then(Value::as_f64)
                    .unwrap_or(100.0);
                let forecast =
                    analysis.get("forecastStatus").and_then(Value::as_str) == Some("risk");
                let (severity, reason) = if remaining <= 0.0 {
                    ("critical", "limit_exhausted")
                } else if remaining <= 10.0 {
                    ("critical", "threshold_critical")
                } else if remaining <= 25.0 {
                    ("warning", "threshold_warning")
                } else if forecast {
                    ("warning", "forecast_before_reset")
                } else {
                    ("none", "healthy")
                };
                if severity != "none" {
                    alerts.push(json!({
                        "provider": provider,
                        "limitType": kind,
                        "severity": severity,
                        "remainingPercent": remaining,
                        "reason": reason,
                        "confidence": analysis.get("confidence").cloned().unwrap_or(Value::Null),
                        "resetAt": analysis.get("resetAt").cloned().unwrap_or(Value::Null)
                    }));
                }
            }
            limits.insert((*kind).to_string(), analysis);
        }
        provider_map.insert(
            provider.to_string(),
            json!({
                "limits": limits,
                "comparison": comparison(rows, Some(provider), now_ms)
            }),
        );
    }
    let providers = Value::Object(provider_map);
    let anomalies = json!({
        "codex": usage_anomaly(rows, "codex", now_ms),
        "claude": usage_anomaly(rows, "claude", now_ms)
    });
    let today = local_date(now_ms, 0);
    let codex_cost = provider_cost(rows, "codex", &today);
    let claude_cost = provider_cost(rows, "claude", &today);
    let costs = json!({
        "basis": "api_list_price_equivalent_not_bill",
        "currency": "USD",
        "pricingAsOf": "2026-07-18",
        "sources": {
            "codex": "https://openai.com/api/pricing/",
            "claude": "https://platform.claude.com/docs/en/about-claude/pricing"
        },
        "providers": {"codex": codex_cost, "claude": claude_cost},
        "estimatedUsd": round(codex_cost["estimatedUsd"].as_f64().unwrap_or(0.0) + claude_cost["estimatedUsd"].as_f64().unwrap_or(0.0), 4)
    });
    let mut details = rows
        .iter()
        .map(|row| {
            let estimated =
                price(&row.provider, &row.model).map(|value| round(row_cost(row, value), 4));
            json!({
                "provider": row.provider,
                "date": row.date,
                "model": row.model,
                "inputTokens": row.input_tokens,
                "cachedInputTokens": row.cached_input_tokens,
                "cacheCreationInputTokens": row.cache_creation_input_tokens,
                "outputTokens": row.output_tokens,
                "reasoningOutputTokens": row.reasoning_output_tokens,
                "totalTokens": row.total_tokens,
                "estimatedUsd": estimated
            })
        })
        .collect::<Vec<_>>();
    details.sort_by(|left, right| {
        right["date"]
            .as_str()
            .cmp(&left["date"].as_str())
            .then_with(|| {
                right["totalTokens"]
                    .as_u64()
                    .cmp(&left["totalTokens"].as_u64())
            })
    });
    details.truncate(500);
    let actions = recommendations(&providers, &costs, &anomalies);
    json!({
        "schemaVersion": 1,
        "generatedAt": iso(now_ms),
        "thresholds": {"warning": 25, "critical": 10},
        "historySampleCount": history.count,
        "usageRowCount": rows.len(),
        "providers": providers,
        "alerts": alerts,
        "anomalies": anomalies,
        "comparison": comparison(rows, None, now_ms),
        "costs": costs,
        "usage": {"rows": details},
        "recommendations": actions
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_analytics(
        history: &[Value],
        current: &[&Value],
        rows: &[UsageRow],
        now_ms: i64,
    ) -> Value {
        let mut series = LimitHistory {
            visible: [true; 2],
            ..Default::default()
        };
        for record in history {
            series.push(record);
        }
        series.finish();
        super::build_analytics(&series, current, rows, now_ms)
    }

    #[test]
    fn history_refresh_tracks_append_visibility_and_removal() {
        let root =
            std::env::temp_dir().join(format!("usage-forecast-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        let path = root.join("2026-12-28.jsonl");
        let record = json!({"source":"codex_session","captured_at":"2026-12-28T00:00:00Z","limits":[{"type":"weekly","remaining_percent":15}]});
        std::fs::write(&path, format!("{record}\n")).unwrap();
        let mut history = LimitHistory::default();
        history.refresh(&root, [true, true], false);
        assert_eq!(history.series[&("codex", "weekly")].len(), 1);
        std::fs::write(&path, format!("{record}\n{record}\n")).unwrap();
        history.refresh(&root, [true, true], false);
        assert_eq!(history.count, 2);
        assert_eq!(history.series[&("codex", "weekly")].len(), 1);
        history.refresh(&root, [false, true], false);
        assert_eq!(history.count, 0);
        assert!(history.series.is_empty());
        history.refresh(&root, [true, true], false);
        assert_eq!(history.count, 2);
        std::fs::remove_file(path).unwrap();
        history.refresh(&root, [true, true], false);
        assert!(history.series.is_empty());
        let _ = std::fs::remove_dir(root);
    }

    #[test]
    fn current_cache_and_savings_prices_are_explicit() {
        let sol = price("codex", "gpt-5.6-sol").unwrap();
        let terra = price("codex", "gpt-5.6-terra").unwrap();
        let luna = price("codex", "gpt-5.6-luna").unwrap();
        assert_eq!(sol.cache_write, 6.25);
        assert_eq!(terra.cache_write, 3.125);
        assert_eq!(luna.cache_write, 1.25);
        assert_eq!(alternative("codex").0, "gpt-5.6-luna");
        assert_eq!(price("claude", "claude-sonnet-5").unwrap().input, 2.0);
        assert_eq!(price("claude", "claude-opus-4-8").unwrap().output, 25.0);
    }

    #[test]
    fn current_readings_suppress_obsolete_alerts_without_adding_history() {
        let now = 1_800_000_000_000_i64;
        let old = json!({
            "source":"codex_session","parse_status":"ok","captured_at":iso(now - HOUR_MS),
            "limits":[{"type":"five_hour","remaining_percent":0},{"type":"weekly","remaining_percent":8}]
        });
        let live = json!({
            "source":"codex_session","parse_status":"ok","captured_at":iso(now),
            "limits":[{"type":"weekly","remaining_percent":8,"resets_at":(now+60_000)/1000}]
        });
        let history = [old];
        let mut report = build_analytics(&history, &[&live], &[], now);
        assert_eq!(report["alerts"].as_array().unwrap().len(), 1);
        assert_eq!(report["alerts"][0]["limitType"], "weekly");
        assert_eq!(report["historySampleCount"], 1);
        assert_eq!(
            report["providers"]["codex"]["limits"]["weekly"]["sourceCapturedAt"],
            iso(now)
        );
        expire_forecasts(&mut report, now + 60_000);
        assert_eq!(report["alerts"], json!([]));
        assert!(report["providers"]["codex"]["limits"]["weekly"].is_null());
        assert_eq!(report["historySampleCount"], 1);
        assert_eq!(report["recommendations"][0]["reason"], "pending");
        for (current, time) in [(&live, now + 60_000), (&history[0], now), (&live, now - 1)] {
            let report = build_analytics(&history, &[current], &[], time);
            assert_eq!(report["alerts"], json!([]));
        }
    }

    #[test]
    fn reset_in_january_is_resolved_against_the_december_capture() {
        let limit = json!({"reset_text":"resets 01/01 00:15"});
        let capture = crate::datetime::parse("2026-12-31T14:45:00Z").unwrap();
        assert_eq!(
            reset_at(&limit, crate::datetime::millis(capture)),
            Some(crate::datetime::millis(capture) + 30 * 60_000)
        );
    }

    #[test]
    fn decision_metrics_are_built_together() {
        let now_ms =
            crate::datetime::millis(crate::datetime::parse("2026-07-18T12:00:00Z").unwrap());
        let reset = (now_ms + 20 * HOUR_MS) / 1000;
        let mut history = [60, 55, 50, 45, 40]
            .iter()
            .enumerate()
            .map(|(index, remaining)| {
                json!({
                    "source": "codex_app_server",
                    "captured_at": iso(now_ms - (4 - index as i64) * HOUR_MS),
                    "parse_status": "ok",
                    "limits": [{"type":"five_hour","remaining_percent":remaining,"resets_at":reset}]
                })
            })
            .collect::<Vec<_>>();
        history.push(json!({
            "source":"claude_statusline_hook","captured_at":iso(now_ms),"parse_status":"ok",
            "limits":[{"type":"five_hour","remaining_percent":8,"reset_text":"resets 07/19 18:00"}]
        }));
        let mut rows = vec![UsageRow {
            provider: "codex".into(),
            date: local_date(now_ms, 0),
            model: "gpt-5.3-codex".into(),
            input_tokens: 40_000,
            cached_input_tokens: 10_000,
            output_tokens: 10_000,
            total_tokens: 50_000,
            ..UsageRow::default()
        }];
        for index in 1..=7 {
            rows.push(UsageRow {
                provider: "codex".into(),
                date: local_date(now_ms, -index),
                model: "gpt-5.3-codex".into(),
                input_tokens: 8_000,
                output_tokens: 2_000,
                total_tokens: 10_000,
                ..UsageRow::default()
            });
        }
        let report = build_analytics(&history, &[&history[4], &history[5]], &rows, now_ms);
        assert_eq!(
            report["providers"]["codex"]["limits"]["five_hour"]["depletionRatePercentPerHour"],
            5.0
        );
        assert_eq!(
            report["providers"]["codex"]["limits"]["five_hour"]["currentRatePercentPerHour"],
            5.0
        );
        assert_eq!(
            report["providers"]["codex"]["limits"]["five_hour"]["safeRatePercentPerHour"],
            2.0
        );
        assert_eq!(
            report["providers"]["codex"]["limits"]["five_hour"]["requiredReductionPercent"],
            60.0
        );
        assert_eq!(
            report["providers"]["codex"]["limits"]["five_hour"]["sourceCapturedAt"],
            iso(now_ms)
        );
        assert_eq!(
            report["providers"]["codex"]["limits"]["five_hour"]["willExhaustBeforeReset"],
            true
        );
        assert!(
            report["providers"]["codex"]["limits"]["five_hour"]["expectedExhaustionEarliestAt"]
                .is_string()
        );
        assert!(
            report["providers"]["codex"]["limits"]["five_hour"]["expectedExhaustionLatestAt"]
                .is_string()
        );
        assert_eq!(
            report["providers"]["codex"]["limits"]["five_hour"]["confidence"],
            "medium"
        );
        assert_eq!(report["anomalies"]["codex"]["detected"], true);
        assert!(report["costs"]["estimatedUsd"].as_f64().unwrap() > 0.0);
        assert!(!report["recommendations"].as_array().unwrap().is_empty());
    }

    #[test]
    fn missing_forecast_inputs_are_unknown_instead_of_safe() {
        let now_ms =
            crate::datetime::millis(crate::datetime::parse("2026-07-18T12:00:00Z").unwrap());
        let limit = analyze_limit(
            &[Sample {
                captured_ms: now_ms,
                remaining: 80.0,
                limit: json!({"type": "five_hour", "remaining_percent": 80}),
            }],
            now_ms,
        );
        assert_eq!(limit["forecastStatus"], "unknown");
        assert!(limit["willExhaustBeforeReset"].is_null());
    }

    #[test]
    fn forecast_range_overlapping_reset_is_unknown() {
        let now_ms =
            crate::datetime::millis(crate::datetime::parse("2026-07-18T12:00:00Z").unwrap());
        let reset = (now_ms + 8 * HOUR_MS) / 1000;
        let values = [60.0, 55.0, 50.0, 45.0, 40.0]
            .iter()
            .enumerate()
            .map(|(index, remaining)| Sample {
                captured_ms: now_ms - (4 - index as i64) * HOUR_MS,
                remaining: *remaining,
                limit: json!({"type": "five_hour", "remaining_percent": remaining, "resets_at": reset}),
            })
            .collect::<Vec<_>>();
        let limit = analyze_limit(&values, now_ms);
        assert_eq!(limit["forecastStatus"], "unknown");
        assert!(limit["willExhaustBeforeReset"].is_null());
    }

    #[test]
    fn frequent_unchanged_samples_do_not_force_low_confidence() {
        let now_ms =
            crate::datetime::millis(crate::datetime::parse("2026-07-20T12:00:00Z").unwrap());
        let reset = (now_ms + 3 * DAY_MS) / 1000;
        let values = (0..=24)
            .map(|index| Sample {
                captured_ms: now_ms - (24 - index) * HOUR_MS / 2,
                remaining: 80.0 - (index / 2) as f64,
                limit: json!({
                    "type": "weekly",
                    "remaining_percent": 80.0 - (index / 2) as f64,
                    "window_duration_mins": 10_080,
                    "resets_at": reset
                }),
            })
            .collect::<Vec<_>>();

        let limit = analyze_limit(&values, now_ms);

        assert_eq!(limit["confidence"], "high");
        assert_eq!(limit["depletionEventCount"], 12);
        assert_eq!(limit["observedIntervalCount"], 6);
        assert_eq!(limit["forecastSpreadPercent"], 10.0);
        assert_eq!(limit["depletionRatePercentPerHour"], 1.0);
    }

    /// 한도 문구 하나짜리 `providers` 값을 만든다.
    fn limits_with(provider: &str, remaining: f64) -> Value {
        json!({provider: {"limits": {"five_hour": {"remainingPercent": remaining}}}})
    }

    /// 오늘 토큰 사용량과 절약 여지를 담은 `costs` 값을 만든다.
    fn costs_with(codex_tokens: u64, claude_tokens: u64) -> Value {
        json!({"providers": {
            "codex": {"totalTokens": codex_tokens, "savings": Value::Null},
            "claude": {"totalTokens": claude_tokens, "savings": Value::Null}
        }})
    }

    #[test]
    fn zero_remaining_is_exhausted_instead_of_nearly_depleted() {
        let now_ms =
            crate::datetime::millis(crate::datetime::parse("2026-07-27T08:25:00Z").unwrap());
        let history = vec![json!({
            "source": "claude_statusline_hook",
            "captured_at": iso(now_ms),
            "parse_status": "ok",
            "limits": [{
                "type": "five_hour",
                "remaining_percent": 0,
                "resets_at": (now_ms + HOUR_MS) / 1000
            }]
        })];
        let report = build_analytics(&history, &[&history[0]], &[], now_ms);
        let alert = report["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["provider"] == "claude")
            .expect("Claude 소진 알림이 있어야 한다");
        assert_eq!(alert["severity"], "critical");
        assert_eq!(alert["reason"], "limit_exhausted");

        let recommendation = report["recommendations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["provider"] == "claude")
            .expect("Claude 소진 행동이 있어야 한다");
        assert_eq!(recommendation["reason"], "limit_exhausted");
        let action = recommendation["action"].as_str().unwrap();
        assert!(action.contains("모두 사용했습니다"), "실제 문구: {action}");
        assert!(action.contains("새 작업을 멈추세요"), "실제 문구: {action}");
        assert!(
            !action.contains("줄이세요"),
            "소진 뒤에 감속을 권하면 안 된다: {action}"
        );
    }

    #[test]
    fn more_urgent_provider_leads_regardless_of_iteration_order() {
        let providers = json!({
            "codex": {"limits": {"five_hour": {"remainingPercent": 8.0}}},
            "claude": {"limits": {"five_hour": {"remainingPercent": 3.0}}}
        });
        let actions = recommendations(&providers, &costs_with(1_000, 1_000), &json!({}));
        assert_eq!(actions[0]["provider"], "claude");
        assert_eq!(actions[0]["reason"], "critical_limit");
    }

    #[test]
    fn equal_priority_is_broken_by_usage_not_provider_order() {
        // 두 공급자가 같은 우선순위·같은 잔여 비율이면 오늘 더 많이 쓴 쪽이 앞선다.
        let providers = json!({
            "codex": {"limits": {"five_hour": {"remainingPercent": 5.0}}},
            "claude": {"limits": {"five_hour": {"remainingPercent": 5.0}}}
        });
        let actions = recommendations(&providers, &costs_with(10_000, 90_000), &json!({}));
        assert_eq!(actions[0]["provider"], "claude");

        let flipped = recommendations(&providers, &costs_with(90_000, 10_000), &json!({}));
        assert_eq!(flipped[0]["provider"], "codex");
    }

    #[test]
    fn spike_recommendation_names_its_provider() {
        let anomalies = json!({"claude": {"detected": true, "multiplier": 3.4}});
        let actions = recommendations(
            &limits_with("claude", 80.0),
            &costs_with(0, 50_000),
            &anomalies,
        );
        let spike = actions
            .iter()
            .find(|item| item["reason"] == "token_spike")
            .expect("token_spike 문구가 있어야 한다");
        assert_eq!(spike["provider"], "claude");
        assert!(
            spike["action"].as_str().unwrap().starts_with("Claude "),
            "급증 문구는 대상 공급자로 시작해야 한다: {}",
            spike["action"]
        );
    }

    #[test]
    fn savings_recommendation_stays_within_its_provider() {
        let costs = json!({"providers": {
            "codex": {"totalTokens": 0, "savings": Value::Null},
            "claude": {
                "totalTokens": 90_000,
                "savings": {"toModel": "claude-haiku-4.5", "estimatedUsd": 1.25, "percent": 42.0}
            }
        }});
        let actions = recommendations(&limits_with("claude", 80.0), &costs, &json!({}));
        let savings = actions
            .iter()
            .find(|item| item["reason"] == "model_savings")
            .expect("model_savings 문구가 있어야 한다");
        let action = savings["action"].as_str().unwrap();
        assert_eq!(savings["provider"], "claude");
        assert!(action.starts_with("Claude의 "), "실제 문구: {action}");
        assert!(
            !action.contains("gpt-"),
            "다른 공급자 모델을 권하면 안 된다: {action}"
        );
    }

    #[test]
    fn every_recommendation_names_its_target_provider() {
        let providers = json!({
            "codex": {"limits": {"five_hour": {"remainingPercent": 6.0}}},
            "claude": {"limits": {"five_hour": {"remainingPercent": 4.0}}}
        });
        let anomalies = json!({
            "codex": {"detected": true, "multiplier": 2.1},
            "claude": {"detected": true, "multiplier": 3.4}
        });
        let actions = recommendations(&providers, &costs_with(20_000, 80_000), &anomalies);
        for action in &actions {
            let provider = action["provider"].as_str().expect("provider가 있어야 한다");
            let text = action["action"].as_str().unwrap();
            assert!(
                text.contains(provider_label(provider)),
                "문구에 대상 공급자가 없다: {text}"
            );
        }
    }

    #[test]
    fn truncation_keeps_each_provider_represented() {
        // Codex가 더 위급해 상위를 채우더라도 Claude 문구가 최소 하나 남아야 한다.
        let providers = json!({
            "codex": {"limits": {
                "five_hour": {"remainingPercent": 2.0},
                "weekly": {"remainingPercent": 3.0},
                "monthly": {"remainingPercent": 4.0}
            }},
            "claude": {"limits": {"five_hour": {"remainingPercent": 90.0}}}
        });
        let anomalies = json!({
            "codex": {"detected": true, "multiplier": 2.1},
            "claude": {"detected": true, "multiplier": 1.9}
        });
        let actions = recommendations(&providers, &costs_with(80_000, 10_000), &anomalies);
        assert!(actions.len() <= RECOMMENDATION_LIMIT);
        assert!(actions.iter().any(|item| item["provider"] == "claude"));
        assert!(actions.iter().any(|item| item["provider"] == "codex"));
    }

    #[test]
    fn warning_threshold_produces_its_own_recommendation() {
        // 25% 경고가 뜨는데 권장 문구가 없어 다른 공급자의 info 문구가 대표로 올라오던 회귀.
        let providers = json!({
            "claude": {"limits": {"five_hour": {"remainingPercent": 25.0}}},
            "codex": {"limits": {"five_hour": {"remainingPercent": 80.0}}}
        });
        let costs = json!({"providers": {
            "codex": {
                "totalTokens": 500_000, "primaryModel": "gpt-5.5",
                "savings": {"toModel": "gpt-5.6-luna", "estimatedUsd": 0.11, "percent": 60.0}
            },
            "claude": {"totalTokens": 90_000, "primaryModel": "claude-opus-5", "savings": Value::Null}
        }});
        let actions = recommendations(&providers, &costs, &json!({}));
        assert_eq!(actions[0]["provider"], "claude");
        assert_eq!(actions[0]["reason"], "threshold_warning");
        assert_eq!(actions[0]["priority"], "warning");
        let text = actions[0]["action"].as_str().unwrap();
        assert!(
            text.contains("Sonnet"),
            "Opus 사용자에게는 Sonnet을 권해야 한다: {text}"
        );
        assert!(
            text.contains("reasoning effort"),
            "effort 안내가 있어야 한다: {text}"
        );
    }

    #[test]
    fn model_ladder_steps_down_one_tier() {
        assert_eq!(lower_tier_model("claude", "claude-fable-5"), Some("Opus"));
        assert_eq!(lower_tier_model("claude", "claude-opus-5"), Some("Sonnet"));
        assert_eq!(
            lower_tier_model("claude", "claude-sonnet-4-6"),
            Some("Haiku")
        );
        assert_eq!(
            lower_tier_model("claude", "claude-haiku-4-5-20251001"),
            None
        );
        assert_eq!(
            lower_tier_model("codex", "gpt-5.6-sol"),
            Some("GPT-5.6 Terra")
        );
        assert_eq!(lower_tier_model("codex", "gpt-5.4"), Some("GPT-5.6 Luna"));
        assert_eq!(lower_tier_model("codex", "unknown"), None);
    }

    #[test]
    fn offload_is_suggested_only_when_the_other_provider_has_room() {
        let costs = json!({"providers": {
            "codex": {"totalTokens": 0, "primaryModel": Value::Null, "savings": Value::Null},
            "claude": {"totalTokens": 90_000, "primaryModel": "claude-opus-5", "savings": Value::Null}
        }});
        let roomy = json!({
            "claude": {"limits": {"five_hour": {"remainingPercent": 20.0}}},
            "codex": {"limits": {"five_hour": {"remainingPercent": 90.0}}}
        });
        let actions = recommendations(&roomy, &costs, &json!({}));
        assert!(
            actions[0]["action"]
                .as_str()
                .unwrap()
                .contains("Codex로 나누세요")
        );

        // Codex도 빠듯하면 그쪽으로 넘기라고 말하지 않는다.
        let tight = json!({
            "claude": {"limits": {"five_hour": {"remainingPercent": 20.0}}},
            "codex": {"limits": {"five_hour": {"remainingPercent": 30.0}}}
        });
        let actions = recommendations(&tight, &costs, &json!({}));
        let claude = actions
            .iter()
            .find(|item| item["provider"] == "claude")
            .unwrap();
        assert!(
            !claude["action"]
                .as_str()
                .unwrap()
                .contains("Codex로 나누세요")
        );

        // 연결되지 않은 공급자로 나누라고 말하지 않는다.
        let alone = json!({"claude": {"limits": {"five_hour": {"remainingPercent": 20.0}}}});
        let actions = recommendations(&alone, &costs, &json!({}));
        assert!(!actions[0]["action"].as_str().unwrap().contains("나누세요"));
    }

    #[test]
    fn healthy_recommendation_has_no_provider() {
        let safe =
            json!({"codex":{"limits":{"weekly":{"forecastStatus":"safe","remainingPercent":80}}}});
        let actions = recommendations(&safe, &costs_with(0, 0), &json!({}));
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["reason"], "healthy");
        assert!(actions[0]["provider"].is_null());
    }
}
