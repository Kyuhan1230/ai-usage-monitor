"use strict";

// 최신성 판정은 수집 프로세스 유무가 아니라 마지막 단발 캡처 시각을 사용한다.

(function exposeStatusHealth(root, factory) {
  const api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
    return;
  }
  root.usageStatusHealth = api;
}(typeof globalThis !== "undefined" ? globalThis : window, () => {
  const RETRYING_STATES = new Set([
    "capture_failed",
    "idle_wait_skipped",
    "parse_failed_retrying",
    "parse_failed_waiting_next_poll",
    "restarting_session",
    "retrying_session",
    "session_exited",
  ]);
  const UPDATING_STATES = new Set(["capturing", "session_starting"]);

  function freshnessLimitMs(freshnessMs) {
    return Number.isFinite(freshnessMs) && freshnessMs > 0 ? freshnessMs : 10 * 60 * 1000;
  }

  function isFresh(ageMs, freshnessMs) {
    return Number.isFinite(ageMs) && ageMs >= 0 && ageMs <= freshnessLimitMs(freshnessMs);
  }

  function stateText({ connected, ageMs, staleText, captureState, freshnessMs }) {
    if (RETRYING_STATES.has(captureState)) {
      return "재시도";
    }
    if (UPDATING_STATES.has(captureState) && !isFresh(ageMs, freshnessMs)) {
      return "갱신 중";
    }
    if (!connected) {
      return "확인 필요";
    }
    return isFresh(ageMs, freshnessMs) ? "최신" : staleText;
  }

  function resetCountdown(resetMs, now) {
    if (!Number.isFinite(resetMs)) return "";
    const minutes = Math.ceil((resetMs - now) / 60000);
    if (minutes <= 0) return "리셋 후 대기";
    if (minutes < 60) return `${minutes}분 후 리셋`;
    const hours = Math.floor(minutes / 60);
    if (hours < 24) return `${hours}시간 ${minutes % 60}분 후 리셋`;
    return `${Math.floor(hours / 24)}일 ${hours % 24}시간 후 리셋`;
  }

  function limitReading(limit, now) {
    const percent = limit?.remaining_percent;
    if (!Number.isInteger(percent) || percent < 0 || percent > 100) return null;
    const resetMs = limit.resetAtMs;
    const expired = Number.isFinite(resetMs) && resetMs <= now;
    return { percent: expired ? null : percent, countdown: resetCountdown(resetMs, now), resetMs };
  }

  return { freshnessLimitMs, isFresh, stateText, limitReading };
}));
