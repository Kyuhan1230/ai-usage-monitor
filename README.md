<p align="center">
  <img src="assets/codex-claude-usage.png" width="112" alt="Codex Claude Usage icon">
</p>

<h1 align="center">Codex Claude Usage</h1>

<p align="center">
  <strong>See your Codex and Claude limits in the Windows taskbar and choose which tools appear in a compact window.</strong><br>
  View remaining quota and reset times at a glance. With enough local history, see whether your limit may run out before it resets.
</p>

<p align="center">
  <a href="https://github.com/Kyuhan1230/ai-usage-monitor/releases/latest/download/Codex-Claude-Usage-Setup.exe"><strong>Download for Windows</strong></a>
  · <a href="docs/README.ko.md">한국어 문서</a>
  · <a href="docs/CODEX_USAGE_LIMIT_WINDOWS.md">Codex usage-limit guide</a>
  · <a href="#installation-and-trust">Installation & trust</a>
  · <a href="https://github.com/Kyuhan1230/ai-usage-monitor/issues/new?template=bug_report.yml">Report a bug</a>
  · <a href="https://github.com/Kyuhan1230/ai-usage-monitor/discussions">Give feedback</a>
</p>

<p align="center">
  <a href="https://github.com/Kyuhan1230/ai-usage-monitor/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Kyuhan1230/ai-usage-monitor/actions/workflows/ci.yml/badge.svg"></a>
  <a href="https://github.com/Kyuhan1230/ai-usage-monitor/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Kyuhan1230/ai-usage-monitor?display_name=tag&sort=semver"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/github/license/Kyuhan1230/ai-usage-monitor"></a>
  <img alt="Windows 10+" src="https://img.shields.io/badge/Windows-10%2B-0078D4?logo=windows">
</p>

<p align="center">
  <img src="docs/images/demo.gif" alt="Codex Claude Usage showing remaining limits, an exhaustion forecast, a usage spike, and an action recommendation" width="900">
</p>

<p align="center">
  <a href="docs/images/walkthrough-45s.mp4">Watch the 45-second walkthrough</a>
</p>

Codex already provides `/usage`, `/status`, and `/statusline` for checking limits inside the terminal. Use those official commands if occasional checks are enough.

This app is for heavy Windows users of **Codex CLI**, **Claude Code**, or both who want to know:

- How much quota remains, and when does it reset?
- Can I keep both providers visible outside the active terminal?
- If the recent pace continues, could the limit run out before reset?
- Is today's usage unusually high compared with my own recent history?

The app processes usage locally. There is no developer-operated analytics server, advertising, or remote usage telemetry.

## Guides

- [How to check Codex usage limits on Windows](docs/CODEX_USAGE_LIMIT_WINDOWS.md) — official `/usage`, `/status`, and `/statusline` options, plus an always-visible Windows alternative.
- [Korean installation and usage guide](docs/README.ko.md)
- [Privacy and local data inventory](docs/PRIVACY.md)

## What you get

| See now | Learn over time | Keep local |
| --- | --- | --- |
| Remaining quota, reset time, provider status, and a compact Windows view | Forecast range, confidence, and usage-spike detection after local history builds | No prompt or response storage, no product telemetry server, and no listening port |

<p align="center">
  <img src="docs/images/app-insights.png" alt="Usage Insights with exhaustion forecasts, thresholds, comparisons, usage spikes, cost estimates, and recommendations" width="100%">
</p>

## Installation and trust

1. Download `Codex-Claude-Usage-Setup-<version>.exe` from the [latest GitHub Release](https://github.com/Kyuhan1230/ai-usage-monitor/releases/latest).
2. Compare its SHA-256 digest with the digest shown on the Release page.
3. Run the installer. The first launch opens Setup, where either Codex CLI or Claude Code is enough to begin.
4. In Setup, verify the suggested local path or enter the full path to a trusted `codex.exe` or `claude.exe`. Select **Review file** and check the path and SHA-256 in the Windows confirmation dialog. Repeat this after a CLI binary changes. The first upgrade to 1.2.18 also requires this step.
5. Sign in through the tool's own CLI, then select **Check status again → Finish setup**.

> [!WARNING]
> The current Windows installer is **not Authenticode-signed**. The SignPath Foundation application was not approved on 2026-07-23 because the project does not yet have enough external adoption and independent references. Windows SmartScreen may therefore show **Unknown publisher**. This status is disclosed rather than hidden.

From 1.2.18 onward, the updater requires the signed version to match the announced version and checks the exact GitHub installer URL before downloading. That protects update integrity, but it does not create a trusted Windows publisher identity.

Before running an unsigned beta:

- Download only from this repository's [GitHub Releases](https://github.com/Kyuhan1230/ai-usage-monitor/releases).
- Verify the SHA-256 digest published by GitHub and repeated in the release notes.
- Review the [privacy policy](docs/PRIVACY.md), [security policy](SECURITY.md), and [code-signing policy](docs/CODE_SIGNING_POLICY.md).
- If you prefer not to run an unsigned binary, [build from source](#build-from-source) or wait for a future signed release.

Install the standalone CLI from the provider's official guide if needed. The installer does not download CLI scripts or WebView2. The app accepts native executables only and skips npm command shims.

The project currently publishes an NSIS installer, not a portable ZIP.

## Privacy boundary

- Reads quota numbers through installed, already authenticated CLIs.
- Reads new token counts from local Codex and Claude session JSONL files.
- Does **not** store authentication tokens, browser cookies, prompts, or response text.
- Stores status, settings, history, and derived analytics under `~/.codex-usage-wrapper`.
- Opens no local HTTP server or listening port.
- **Auto-refresh** follows local changes. With automatic checks enabled, visible and approved Codex runs every three minutes. Claude checks run as needed at least five minutes apart.
- **Today’s tokens** in the compact window follow local usage even when the quota percentage stays the same. Totals use the Korean calendar day (KST). Each reported limit shows a countdown when the provider supplies a reset time.
- Contacts GitHub Releases to check for updates. Provider network requests are made by the respective CLIs.

See [PRIVACY.md](docs/PRIVACY.md) for the complete data and network inventory.

## Screens

Choose **Save tokens** to see the last seven days of usage and the first issue to check. This view runs on your PC without model calls. The copy button copies a short, fixed instruction you can paste into your next request. It never edits a project or sends a message. The chart separates fresh input, output and cache reads. The shares describe usage and do not predict costs or savings.

Choose **Projects** in the details window to compare working folders over time and inspect tasks. Attribution follows the session working directory. Unknown directories remain unassigned. Expand a task for evidence of repeated tool inputs, recorded errors or large uncached inputs. Flags are review prompts. Token counts cover the whole task. Project data stays in memory and parent paths are hidden by default.

Switch between **Project** (initial folder), **Session** (one local conversation log) and **Directory** (working folder at the time of the task). Select up to five entries and choose **Review selection** for local recommendations. Inspect the request before copying it or asking Codex. Only a confirmed request through the approved CLI sends the selected metrics to Codex and can use quota. This also applies when you select Claude data. Only group totals and short signals for flagged examples are included in the request. Reopening the same selection with identical data in the same window can reuse the last answer for ten minutes. See [privacy details](docs/PRIVACY.md).

Use the checkboxes at the top of the compact view to show Codex, Claude, or both. Hiding a tool keeps its login and history; it also excludes the tool from the app's display and refreshes until it is shown again.

Turn on **Auto-refresh** in the compact window or Setup. The app watches for local session changes, reads recent Codex quota events and follows Claude statusLine updates. The compact window, Insights, token details, taskbar and tray update together. **Refresh** still requests a fresh reading manually. Turning off automatic checks stops session monitoring and automatic CLI requests. An installed Claude statusLine hook can still deliver updates.

The widget on the primary monitor's horizontal taskbar shows the lowest remaining limit for each visible tool. When both are shown, they appear side by side; Setup lets you choose their order. When only one is shown, it uses the full widget size. Hover over the tray icon to see the visible tools' limits. Stale values and failed refreshes are indicated.

<table>
  <tr>
    <th width="40%">Compact view</th>
    <th width="60%">Setup and health</th>
  </tr>
  <tr>
    <td align="center"><img src="docs/images/app-compact.png" alt="Compact side-by-side Codex and Claude usage dashboard" width="100%"></td>
    <td align="center"><img src="docs/images/app-setup.png" alt="Setup screen with provider connections, theme, and language controls" width="100%"></td>
  </tr>
  <tr>
    <td>See remaining quota, reset time, and connection status in a small window.</td>
    <td>Check CLI login, Claude events, local details, and Windows startup behavior.</td>
  </tr>
</table>

<details>
<summary><strong>Local token details</strong></summary>

<p align="center">
  <img src="docs/images/app-details.png" alt="Local token details grouped by date and model" width="100%">
</p>

</details>

The screenshots use representative sample data and do not contain personal sessions or local usage.

## How it differs

The product is deliberately narrow: a Windows decision surface for two AI coding tools.

| Question | Answer shown by the app |
| --- | --- |
| Will I run out before reset? | Observed burn rate, forecast range, and confidence |
| Why did usage suddenly accelerate? | Quota and token spike detection against your recent median |
| Did I use more than usual? | Yesterday and previous-seven-day comparisons |
| What should I change now? | Slowdown percentage, repetitive-work review, and model-switch suggestion |
| Where does my data go? | Local files and local app windows; no product telemetry |

Tools such as [ccusage](https://github.com/ryoppippi/ccusage) are better when broad provider support, terminal automation, or JSON output is the priority. Codex Claude Usage instead connects Codex and Claude quotas with forecasting and action recommendations in a Windows tray app.

## Resource use

The taskbar widget keeps a small WebView2 window open when the main window is closed. Current-version memory use has not been measured. Earlier measurements and their context are in the [engineering story](docs/ENGINEERING_STORY.md).

## How it works

```mermaid
flowchart LR
    A["Manual refresh"] --> B["One Codex app-server request"]
    A --> C["One Claude /usage fallback"]
    D["Codex every 3 min or Claude activity / stale data"] --> E["Approved CLI only, Claude at least 5 min apart"]
    E --> B
    E --> C
    F["Claude statusLine event"] --> G["Local status JSON"]
    B --> G
    C --> G
    H["Local session JSONL"] --> I["Incremental token totals"]
    H --> L["Recent Codex quota events"] --> G
    G --> J["Forecasts, alerts, recommendations"]
    I --> J
    J --> K["Local app window"]
```

Codex collection requests only `account/rateLimits/read` from the installed CLI's app server. Claude uses `statusLine` events and a one-shot `/usage` fallback. Session readers aggregate token numbers without copying prompt or response bodies into analytics.

For the design rationale, formulas, confidence thresholds, anomaly rules, WebView lifecycle, and unsigned-beta tradeoffs, read [Building a Windows quota forecaster for Codex CLI and Claude Code](docs/ENGINEERING_STORY.md).

## Build from source

Requirements:

- Windows 10 or later
- Node.js 22.12 or later
- Rust stable MSVC toolchain
- Microsoft C++ Build Tools and WebView2

```powershell
git clone https://github.com/Kyuhan1230/ai-usage-monitor.git
cd ai-usage-monitor
npm ci
npm test
npm run app
npm run dist
```

The NSIS installer is written to `src-tauri/target/release/bundle/nsis/`.

## Current limitations

- Windows only.
- Codex collection depends on account-method support in the installed Codex CLI.
- Claude's one-shot fallback depends on the current `/usage` output format.
- Cost is a list-price API equivalent, not the user's subscription bill.
- Subscription tier and exact credits are not inferred.
- Public installers are currently unsigned with Authenticode.

## Feedback and contributing

Early beta feedback is especially useful for installation failures, CLI compatibility, forecast usefulness, and SmartScreen drop-off.

- [Share beta feedback](https://github.com/Kyuhan1230/ai-usage-monitor/issues/new?template=beta_feedback.yml)
- [Report a bug](https://github.com/Kyuhan1230/ai-usage-monitor/issues/new?template=bug_report.yml)
- [Request a feature](https://github.com/Kyuhan1230/ai-usage-monitor/issues/new?template=feature_request.yml)
- [Read the contribution guide](CONTRIBUTING.md)

Do not attach raw session JSONL, authentication data, or unredacted home-directory paths.

## License

[MIT License](LICENSE) · Copyright © 2026 kyuhan1230

Third-party components and trademarks are described in [third-party notices](THIRD_PARTY_NOTICES.md).

This is an independent project and is not affiliated with or endorsed by OpenAI or Anthropic. OpenAI, Codex, Anthropic, and Claude names and marks belong to their respective owners.
