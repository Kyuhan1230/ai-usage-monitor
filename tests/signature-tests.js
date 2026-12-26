"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");
const target = process.env.CARGO_TARGET_DIR || path.resolve("src-tauri", "target");
const verifier = path.resolve(target, "debug", "examples", "verify_updater_signature" + (process.platform === "win32" ? ".exe" : ""));
const cli = path.resolve("node_modules", "@tauri-apps", "cli", "tauri.js");
const dir = fs.mkdtempSync(path.join(os.tmpdir(), "usage-updater-test-"));
const key = path.join(dir, "fixture.key");
const installer = path.join(dir, "fixture.exe");
const config = path.join(dir, "fixture.json");
const version = require("../package.json").version;

function signer(args) {
  const env = { ...process.env };
  for (const name of Object.keys(env)) if (name.startsWith("TAURI_SIGNING_")) delete env[name];
  const child = spawnSync(process.execPath, [cli, "signer", ...args], {
    cwd: dir, stdio: "ignore", timeout: 30000,
    env,
  });
  assert.equal(child.status, 0, "Ephemeral test signing failed");
}

function verify(expected, valid) {
  const result = spawnSync(verifier, [config, installer, installer + ".sig", expected], { timeout: 10000 });
  if (result.error) throw result.error;
  assert.equal(result.status, valid ? 0 : 1, "Unexpected signature verification result");
}

try {
  signer(["generate", "--ci", "-p", "fixture-password", "-w", key]);
  const pubkey = fs.readFileSync(key + ".pub", "utf8").trim();
  fs.writeFileSync(config, JSON.stringify({ plugins: { updater: { pubkey } } }));
  const args = ["sign", "-f", key, "-p", "fixture-password"];
  fs.writeFileSync(installer, "fixture1");
  signer([...args, "--app-version", version, installer]);
  verify(version, true);
  verify("99.0.0", false);
  fs.writeFileSync(installer, "fixture2");
  verify(version, false);
  fs.unlinkSync(installer + ".sig");
  signer([...args, installer]);
  verify(version, false);
  console.log("PASS signed installer, wrong version, one-byte change, missing signed version");
} finally {
  for (const name of [key, key + ".pub", config, installer, installer + ".sig"]) {
    fs.rmSync(name, { force: true });
  }
  fs.rmdirSync(dir);
}
