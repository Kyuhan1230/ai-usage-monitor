<p align="center">
  <img src="assets/codex-claude-usage.png" width="112" alt="Codex Claude Usage icon">
</p>

<h1 align="center">Codex Claude Usage</h1>

<p align="center">
  <strong>Check Codex and Claude limits in the Windows taskbar. Find repeated work and spend fewer tokens on the next task.</strong><br>
  See which project, session or working folder used the tokens. Copy a suggestion to try in your next request.
</p>

<p align="center">
  <a href="https://github.com/Kyuhan1230/ai-usage-monitor/releases/latest/download/Codex-Claude-Usage-Setup.exe"><strong>Download for Windows</strong></a>
  · <a href="#how-to-use-fewer-tokens">Reduce token use</a>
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
  <img src="docs/images/compact-en.png" alt="Compact window with Codex and Claude quotas, reset times and the Save tokens button" width="448">
</p>

## How to use fewer tokens

Open **Save tokens** in the compact window. The app checks the last seven days of local records by default. Viewing suggestions and copying an instruction use **zero model tokens**.

![Sample showing 100 million tokens, eight empty waits in one task and the instruction to copy](docs/images/save-tokens-en.png)

### Where did 100 million tokens go?

In this sample, **90 million** tokens came from cache reads, **8 million** from fresh input and **2 million** from output. The 90% figure is the share of all tokens read from cache. To find an opportunity to save, look at what the tool did during a task.

1. **Find one habit to change.** Under **Empty waits**, the count is one task. The evidence shows that this task checked for a result eight times without getting new output. Select the folder and timestamp to open that task in its session.
2. **Check the context.** If the build could safely run unattended, choose **Save → Empty waits → Copy instruction**. Paste the sentence into your next build request.

   > Wait for builds and tests to finish. Avoid polling. Inspect only failed steps and relevant logs.

3. **Compare similar work.** Expand both tasks in **Session**. Compare **Empty / all waits** and **Uncached input**. If the same tests pass and fresh input drops from 80,000 to 52,000 tokens, the second build used 28,000 fewer fresh input tokens (35%). That example compares two builds. The app cannot predict how much a change will save.

### What to try for each signal

| Signal in one task | What triggered it | Change your next request |
| --- | --- | --- |
| Empty waits | At least 3 Codex waits returned no new output while the command was still running | Wait for completion or failure. Check once if the job exceeds its expected duration. |
| Repeated calls | The same tool received identical input at least 3 times | Reuse the last result while the file or command inputs are unchanged. |
| Repeated failures | At least 2 failures were recorded | Check whether they have the same cause. Fix the first error and rerun the affected check. |
| Heavy fresh input | At least 5 usage events, 50,000 or more fresh input tokens, and at least 20 times as much fresh input as output | Start with the diff and 20 lines around the error. Widen the search if needed. |
| Long context | At least 5 Codex inputs reached 200,000 tokens each, including cache reads | Ask the current chat for a five-line handoff. Start a new chat with the goal, changed files, test results and remaining work. |

One task can trigger several signals. Its token count covers the whole task, including necessary work. Tokens after a wait can include cached input and later work. The chart does not measure avoidable cost. If no task crosses a threshold, the app says **No strong signals**.

### Find the project, session or folder

- **Project** groups sessions by their starting folder. Use it to find where most tokens went.
- **Session** shows one conversation log at a time. Expand a task to see its usage and the reason it was flagged.
- **Directory** groups work by the folder recorded when each task ran. If a session started in `shop` and later ran a task in `shop/api`, that task appears under the `shop` project and the `shop/api` directory. The app cannot infer which files were edited. Missing folders appear as **Unassigned**.

These are three views of the same usage. Compare them over the same period and avoid adding their totals. Periods use Korean time (KST). Parent paths are hidden by default.

### Get a second opinion from Codex

Check up to five entries in one view and choose **Review selection**. You can stop here and use the local suggestions for free. Open **Inspect the Codex request** to read the text. **Copy request** puts it on the clipboard.

**Ask Codex** can use quota. After Windows confirmation, the approved Codex CLI sends numbered group totals and short signals, including any Claude entries you selected. Folder names, file paths, conversations and raw commands are excluded. The same window can reuse the last answer for ten minutes if the selection and data match. [Privacy details](docs/PRIVACY.md)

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
4. In Setup, verify the suggested local path or enter the full path to a trusted `codex.exe` or `claude.exe`. Select **Review file** and check the path and SHA-256 in the Windows confirmation dialog. Repeat this after the CLI binary changes.
5. Sign in through the tool's own CLI, then select **Check status again → Finish setup**.

> [!WARNING]
> The current Windows installer is **not Authenticode-signed**. The SignPath Foundation application was not approved on 2026-07-23 because the project does not yet have enough external adoption and independent references. Windows SmartScreen may therefore show **Unknown publisher**. This status is disclosed rather than hidden.

From 1.2.18 onward, the updater requires the signed version to match the announced version and checks the exact GitHub installer URL before downloading. That protects update integrity, but it does not create a trusted Windows publisher identity.

Before running the installer, check its source and integrity.

- Download only from this repository's [GitHub Releases](https://github.com/Kyuhan1230/ai-usage-monitor/releases).
- Verify the SHA-256 digest published by GitHub and repeated in the release notes.
- Review the [privacy policy](docs/PRIVACY.md), [security policy](SECURITY.md), and [code-signing policy](docs/CODE_SIGNING_POLICY.md).
- If you prefer not to run an unsigned binary, [build from source](#build-from-source) or wait for a future signed release.

Install the standalone CLI from the provider's official guide if needed. The installer does not download CLI scripts or WebView2. The app accepts native executables only and skips npm command shims.

The project currently publishes an NSIS installer, not a portable ZIP.

## Privacy boundary

- Reads quota numbers through installed, already authenticated CLIs.
- Reads new token counts from local Codex and Claude session JSONL files.
- Keeps authentication tokens, cookies and conversation text out of the usage records. Local suggestions run on your PC. Only a confirmed **Ask Codex** review sends the previewed metrics through the approved CLI.
- Stores status, settings, history, and derived analytics under `~/.codex-usage-wrapper`.
- Opens no local HTTP server or listening port.
- **Auto-refresh** follows local changes. With automatic checks enabled, visible and approved Codex runs every three minutes. Claude checks run as needed at least five minutes apart.
- **Today’s tokens** in the compact window follow local usage even when the quota percentage stays the same. Totals use the Korean calendar day (KST). Expand a provider to see the last reading and today’s token count. Reset times appear when the provider supplies them.
- Contacts GitHub Releases to check for updates. Provider network requests are made by the respective CLIs.

See [PRIVACY.md](docs/PRIVACY.md) for the complete data and network inventory.

## Screens

Open **More (⋯)** to choose Codex, Claude or both. Hidden tools keep their login and history. The app skips them during automatic checks.

Enable **More → Auto-refresh** to follow local session changes. The summary, taskbar and tray update when new records arrive. A quota can stay at the same percentage even as token counts rise. **Last known** means the displayed quota comes from an earlier reading. Expand the provider to check its timestamp. Use **More → Refresh** for a manual check.

When you reopen the app, the summary can use cached totals first. Opening **Save tokens** loads task details. If the page is empty, check the provider and date range, then look for local session records in `~/.codex/sessions` or `~/.claude/projects`. With auto-refresh off, use the manual control to recalculate. An installed Claude statusLine hook can still deliver updates.

### Taskbar menu

Hover over the percentage beside the notification area. The number expands into a menu with remaining limits, the next reset and today's tokens. Hover over a tool to preview it. Click a tool or quota to keep it on the taskbar. Pin the menu to keep it open, or press **Esc** to close it. **R** refreshes the current reading. Press **Shift** while clicking the percentage to preview three tools with sample data.

![Taskbar menu opening from the percentage, switching tools and folding back into the taskbar. Sample data.](docs/images/taskbar-menu.gif)

The menu works on the primary horizontal taskbar and hides behind full-screen apps. It follows Windows' reduced motion setting. Use the tray's right-click menu to open the separate summary. To use the previous side-by-side widget, exit the app and start it with `--plain-taskbar`.

**Cursor is optional.** Set **Cursor Settings → Agents → Usage Summary** to **Always** and return to chat. In the taskbar menu, open **Tools → Link Cursor**. While linked, the app checks the visible Usage indicator about every 30 seconds. The active model updates one pool. Open **Plan & Usage** to refresh both together. A saved value keeps its own timestamp. Unsupported layouts, a closed editor or an ambiguous model can prevent a fresh reading. You can also enter the remaining percentage or import a usage CSV locally. CSV totals do not determine subscription limits.

<details>
<summary><strong>Setup and connection checks</strong></summary>

![Setup with provider connections, theme and language controls](docs/images/app-setup.png)

</details>

<details>
<summary><strong>Local token details</strong></summary>

<p align="center">
  <img src="docs/images/app-details.png" alt="Local token details grouped by date and model" width="100%">
</p>

</details>

The screenshots use sample data. The [45-second walkthrough](docs/images/walkthrough-45s.mp4) shows an earlier version of the quota and forecast screens.

## How it differs

Use the compact view to check your limits and the detailed views to investigate changes.

| Question | Answer shown by the app |
| --- | --- |
| Will I run out before reset? | Observed burn rate, forecast range, and confidence |
| Why did usage suddenly accelerate? | Quota and token spike detection against your recent median |
| Did I use more than usual? | Yesterday and previous-seven-day comparisons |
| What should I change in my next request? | An example task, the evidence behind a signal and an instruction to copy |
| Where does my data go? | Usage is analyzed locally. You choose whether to send a review to Codex. |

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

Codex quota checks use `account/rateLimits/read` on the installed CLI's app server. Claude uses `statusLine` events and a one-shot `/usage` fallback. Session readers aggregate token numbers without copying prompt or response bodies into analytics.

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

- Review signals identify work to inspect. They cannot measure waste, guarantee savings or change your prompts automatically.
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
