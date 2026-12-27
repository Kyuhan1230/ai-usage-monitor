"use strict";

const assert = require("assert");
const fs = require("fs");
const os = require("os");
const path = require("path");
const { spawn } = require("child_process");
const { pathToFileURL } = require("url");

const root = path.resolve(__dirname, "..");
const profile = fs.mkdtempSync(path.join(os.tmpdir(), "taskbar-dual-preview-"));
const output = process.env.TASKBAR_PREVIEW_DIR || profile;
fs.mkdirSync(output, { recursive: true });

const browserPath = [
  process.env.CHROME_BIN,
  process.env.PROGRAMFILES && path.join(process.env.PROGRAMFILES, "Google/Chrome/Application/chrome.exe"),
  process.env["PROGRAMFILES(X86)"] && path.join(process.env["PROGRAMFILES(X86)"], "Microsoft/Edge/Application/msedge.exe"),
  "/usr/bin/chromium",
  "/usr/bin/google-chrome",
].filter(Boolean).find((file) => fs.existsSync(file));
if (!browserPath) throw new Error("Chrome or Edge is required; set CHROME_BIN to its executable.");

const browser = spawn(browserPath, [
  "--headless=new", "--disable-gpu", "--no-first-run", "--remote-debugging-port=0",
  `--user-data-dir=${profile}`, "about:blank",
], { windowsHide: true, stdio: ["ignore", "ignore", "pipe"] });
let browserStderr = "";
let browserExit = null;
let browserError = null;
browser.stderr.setEncoding("utf8");
browser.stderr.on("data", (chunk) => { browserStderr = (browserStderr + chunk).slice(-8192); });
browser.on("error", (error) => { browserError = error.message; });
browser.on("exit", (code, signal) => { browserExit = { code, signal }; });
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const browserStartupTimeoutMs = 60_000;

async function main() {
  try {
    let port;
    const startupDeadline = Date.now() + browserStartupTimeoutMs;
    while (Date.now() < startupDeadline) {
      const portFile = path.join(profile, "DevToolsActivePort");
      if (fs.existsSync(portFile)) {
        try {
          const [candidate, browserPath] = fs.readFileSync(portFile, "utf8").split("\n");
          if (/^\d+$/.test(candidate) && browserPath) {
            port = candidate;
            break;
          }
        } catch (error) {
          // Windows may briefly lock the file while the browser writes it.
          if (error.code !== "EBUSY" && error.code !== "ENOENT") throw error;
        }
      }
      if (browserExit || browserError) break;
      await wait(100);
    }
    if (!port) {
      const detail = browserError || (browserExit
        ? `exit code ${browserExit.code}, signal ${browserExit.signal}`
        : `process still running after ${browserStartupTimeoutMs / 1000} seconds`);
      throw new Error(`Chrome failed to start: ${detail}\n${browserStderr.trim()}`);
    }

    const tabs = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    const socket = new WebSocket(tabs[0].webSocketDebuggerUrl);
    await new Promise((resolve, reject) => { socket.onopen = resolve; socket.onerror = reject; });
    let nextId = 0;
    const pending = new Map();
    socket.onmessage = (event) => {
      const message = JSON.parse(event.data);
      if (!message.id || !pending.has(message.id)) return;
      const request = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) request.reject(new Error(message.error.message));
      else request.resolve(message.result);
    };
    function cdp(method, params = {}) {
      return new Promise((resolve, reject) => {
        const id = ++nextId;
        pending.set(id, { resolve, reject });
        socket.send(JSON.stringify({ id, method, params }));
      });
    }
    async function evaluate(expression) {
      const result = await cdp("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
      if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
      return result.result.value;
    }

    await cdp("Page.enable");
    await cdp("Runtime.enable");
    const inject = `(() => {
      const callbacks = [];
      const hidden = () => JSON.parse(localStorage.getItem("mock-hidden-providers") || "[]");
      const tool = { connected: true, ageMs: 0, status: null, hookInstalled: true,
        limits: { five_hour: { remaining_percent: 100 }, weekly: { remaining_percent: 100 }, seven_day: { remaining_percent: 100 } } };
      const snapshot = () => ({
        hiddenProviders: hidden(),
        monitoring: {enabled:window.__monitor !== false},
        providers: { codex: { authState: "authenticated" }, claude: { authState: "authenticated" } },
        codex: tool, claude: tool,
        capture: { codexFreshnessMs: 600000, claudeFreshnessMs: 600000 },
        analytics: null, window: { alwaysOnTop: false, opacity: 0.96 }
      });
      window.__mock = {
        providers: ["codex", "claude"].filter((provider) => !hidden().includes(provider)).map((provider) =>
          ({ provider, percent: 100, stale: false, tooltip: "MOCK " + provider })), light: false
      };
      window.__TAURI__ = {
        core: { invoke: async (command, args = {}) => {
          if (command === "taskbar_usage") return window.__mock;
          if (command === "project_usage") return window.__report(args.query);
          if (command === "prepare_usage_review") return window.__draft(args.selection);
          if (command === "request_usage_review") return window.__requestReview(args.id);
          if (command === "set_provider_hidden") {
            const next = hidden().filter((provider) => provider !== args.provider);
            if (args.hidden) next.push(args.provider);
            localStorage.setItem("mock-hidden-providers", JSON.stringify(next));
            for (const callback of callbacks) callback();
            return next;
          }
          if (command === "fit_compact") {
            window.__fitHeight = args.height;
            return;
          }
          return { ...snapshot(), ...window.__meterChanges };
        } },
        event: { listen: async (_name, callback) => { callbacks.push(callback); window.__notify = callback; return () => {}; } },
        window: { getCurrentWindow: () => ({ startResizeDragging: async () => {} }) }
      };
    })();`;
    await cdp("Page.addScriptToEvaluateOnNewDocument", { source: inject });
    async function navigate(file, width, height, scale = 2) {
      await cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
      await cdp("Page.navigate", { url: pathToFileURL(path.join(root, "src/ui", file)).href });
      for (let attempt = 0; attempt < 100; attempt++) {
        await wait(30);
        if (await evaluate("document.readyState === 'complete' && typeof window.__notify === 'function'")) {
          await wait(50);
          return;
        }
      }
      throw new Error(`${file} preview failed to load`);
    }

    await require("./projects-ui.js")({navigate, evaluate, cdp, wait, output});
    if (process.env.USAGE_DESIGN_LOOP === "1") {
      await require("./ux-design-loops.js")({navigate, evaluate, cdp, wait, output});
    }
    const entryScreenshots = [];
    for (const showClaude of [false, true]) {
      await navigate("compact.html", 560, 380, 1);
      const previous = await evaluate("document.getElementById('show-claude').checked");
      if (previous !== showClaude) {
        await evaluate("document.getElementById('show-claude').click()");
        await wait(100);
      }
      const summary = await evaluate(`({
        codex: document.getElementById("show-codex").checked,
        claude: document.getElementById("show-claude").checked,
        claudeHidden: document.querySelector('[data-tool="claude"]').hidden
      })`);
      assert.deepStrictEqual(summary, { codex: true, claude: showClaude, claudeHidden: !showClaude });

      await navigate("taskbar.html", showClaude ? 144 : 77, 27, 1.5);
      await evaluate("document.documentElement.style.background = '#20242c'");
      const widget = await evaluate(`({
        codex: document.getElementById("codex-value").textContent,
        codexVisible: !document.getElementById("codex-entry").hidden,
        claude: document.getElementById("claude-value").textContent,
        claudeVisible: !document.getElementById("claude-entry").hidden,
        dual: document.body.classList.contains("dual")
      })`);
      assert.strictEqual(widget.codex, "100%");
      assert.strictEqual(widget.codexVisible, true);
      assert.strictEqual(widget.claudeVisible, showClaude);
      assert.strictEqual(widget.dual, showClaude);
      if (showClaude) assert.strictEqual(widget.claude, "100%");
      const screenshot = await cdp("Page.captureScreenshot", { format: "png" });
      const filename = showClaude ? "taskbar-entry-both-100-mock-150pct.png" : "taskbar-entry-codex-only-100-mock-150pct.png";
      const file = path.join(output, filename);
      fs.writeFileSync(file, Buffer.from(screenshot.data, "base64"));
      entryScreenshots.push(file);
    }

    await evaluate("document.documentElement.style.background = '#20242c'");

    async function render(values, width, light = false, height = Math.max(1, Math.round(width * 40 / 116)), scale = 2) {
      await cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: false });
      await evaluate(`window.__mock = ${JSON.stringify({ providers: values, light })}; window.__notify()`);
      return evaluate(`(() => {
        const rect = (element) => {
          const bounds = element.getBoundingClientRect();
          return { left: bounds.left, right: bounds.right, top: bounds.top, bottom: bounds.bottom };
        };
        const result = {
          scrollWidth: document.documentElement.scrollWidth,
          viewportHeight: innerHeight,
          dual: document.body.classList.contains("dual"),
          fontSize: parseFloat(getComputedStyle(document.body).fontSize),
          order: [...document.querySelectorAll(".provider-usage")].filter((element) => !element.hidden).map((element) => element.id),
          entries: {}
        };
        for (const provider of ["codex", "claude"]) {
          const element = document.getElementById(provider + "-entry");
          const label = document.getElementById(provider + "-value");
          const icon = document.getElementById(provider + "-icon");
          result.entries[provider] = {
            visible: !element.hidden, text: label.textContent,
            root: rect(element), label: rect(label), icon: rect(icon),
            classes: [...label.classList], color: getComputedStyle(label).color
          };
        }
        return result;
      })()`);
    }
    const item = (provider, percent, stale = false) => ({ provider, percent, stale, tooltip: `MOCK ${provider}` });
    // The native dual-provider window is 216 physical pixels wide and 40 high.
    for (const scale of [1, 1.25, 1.5, 1.75, 2]) {
      const width = Math.round(216 / scale);
      const height = Math.round(40 / scale);
      for (const values of [[100, 100], [100, null]]) {
        const result = await render([item("codex", values[0]), item("claude", values[1])], width, false, height, scale);
        assert(result.fontSize * scale >= (scale === 1 ? 18 : 22), `Dual text is too small at ${scale * 100}%: ${result.fontSize * scale}px`);
        for (const entry of Object.values(result.entries)) {
          assert(entry.root.left >= -0.2 && entry.root.right <= width + 0.2, `Dual entry clipped at ${scale * 100}%`);
          assert(entry.icon.right <= entry.label.left + 0.2, `Dual icon overlaps value at ${scale * 100}%`);
          assert(entry.label.right <= entry.root.right + 0.2, `Dual value clipped at ${scale * 100}%`);
          assert(entry.label.top >= -0.2 && entry.label.bottom <= height + 0.2, `Dual value clipped vertically at ${scale * 100}%`);
        }
      }
    }
    const widths = [116, 93, 77, 66, 58, 46, 39, 29];
    let layoutChecks = 0;
    for (const width of widths) {
      for (const values of [[22, 81], [100, 100], [100, null], [null, null], [0, 100]]) {
        const result = await render([item("codex", values[0]), item("claude", values[1])], width);
        assert.strictEqual(result.dual, true);
        assert(result.scrollWidth <= width, `Horizontal overflow at ${width}px`);
        assert.strictEqual(result.entries.codex.text, values[0] === null ? "--%" : `${values[0]}%`);
        assert.strictEqual(result.entries.claude.text, values[1] === null ? "--%" : `${values[1]}%`);
        for (const entry of Object.values(result.entries)) {
          assert(entry.visible);
          assert(entry.root.left >= -0.2 && entry.root.right <= width + 0.2, `Entry clipped at ${width}px`);
          assert(entry.label.left >= entry.root.left - 0.2 && entry.label.right <= entry.root.right + 0.2, `Value clipped at ${width}px`);
          assert(entry.icon.left >= entry.root.left - 0.2 && entry.icon.right <= entry.root.right + 0.2, `Icon clipped at ${width}px`);
          assert(entry.icon.right <= entry.label.left + 0.2, `Icon overlaps value at ${width}px`);
          assert(entry.icon.top >= -0.2 && entry.icon.bottom <= result.viewportHeight + 0.2, `Icon clipped vertically at ${width}px`);
          assert(entry.label.top >= -0.2 && entry.label.bottom <= result.viewportHeight + 0.2, `Value clipped vertically at ${width}px`);
        }
        assert(result.entries.codex.root.right <= result.entries.claude.root.left + 0.2);
        layoutChecks++;
      }
    }

    let result = await render([item("codex", 15), item("claude", 10)], 116);
    assert(result.entries.codex.classes.includes("caution"));
    assert(result.entries.claude.classes.includes("warning"));
    assert.strictEqual(result.entries.codex.color, "rgb(255, 209, 92)");
    assert.strictEqual(result.entries.claude.color, "rgb(255, 173, 85)");
    result = await render([item("codex", 15), item("claude", 10)], 116, true);
    assert.strictEqual(result.entries.codex.color, "rgb(128, 93, 0)");
    assert.strictEqual(result.entries.claude.color, "rgb(168, 68, 0)");
    result = await render([item("codex", 5), item("claude", 10, true)], 116);
    assert(result.entries.codex.classes.includes("critical"));
    assert(result.entries.claude.classes.includes("stale"));
    assert(!result.entries.claude.classes.includes("warning"));
    result = await render([item("claude", 81), item("codex", 22)], 116);
    assert.deepStrictEqual(result.order, ["claude-entry", "codex-entry"]);
    let singleChecks = 0;
    for (const provider of ["codex", "claude"]) {
      for (const width of widths) {
        for (const value of [100, null]) {
          result = await render([item(provider, value)], width);
          const entry = result.entries[provider];
          assert.strictEqual(result.dual, false);
          if (width === 116) assert.strictEqual(result.fontSize, 20);
          assert.strictEqual(entry.text, value === null ? "--%" : "100%");
          assert.strictEqual(result.entries[provider === "codex" ? "claude" : "codex"].visible, false);
          assert(entry.root.left >= -0.2 && entry.root.right <= width + 0.2, `Single entry clipped at ${width}px`);
          assert(entry.icon.top >= -0.2 && entry.icon.bottom <= result.viewportHeight + 0.2, `Single icon clipped vertically at ${width}px`);
          assert(entry.label.top >= -0.2 && entry.label.bottom <= result.viewportHeight + 0.2, `Single value clipped vertically at ${width}px`);
          assert(entry.icon.right <= entry.label.left + 0.2 && entry.label.right <= entry.root.right + 0.2, `Single value overlaps at ${width}px`);
          singleChecks++;
        }
      }
    }

    const screenshots = [...entryScreenshots];
    for (const [filename, values, width] of [
      ["taskbar-dual-100-missing-mock-browser.png", [item("codex", 100), item("claude", null)], 116],
      ["taskbar-dual-100-missing-200pct-mock-browser.png", [item("codex", 100), item("claude", null)], 58],
      ["taskbar-dual-63-12-mock-browser.png", [item("codex", 63), item("claude", 12)], 116],
      ["taskbar-dual-63-12-200pct-mock-browser.png", [item("codex", 63), item("claude", 12)], 58],
    ]) {
      await render(values, width);
      const screenshot = await cdp("Page.captureScreenshot", { format: "png" });
      const file = path.join(output, filename);
      fs.writeFileSync(file, Buffer.from(screenshot.data, "base64"));
      screenshots.push(file);
    }
    console.log(JSON.stringify({ entrypointChecks: 2, layoutChecks, singleChecks, widths, screenshots, native: false }, null, 2));
    socket.close();
  } finally {
    browser.kill();
  }
}

main().catch((error) => { console.error(error); process.exitCode = 1; });
