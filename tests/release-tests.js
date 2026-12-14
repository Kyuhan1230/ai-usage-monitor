#!/usr/bin/env node
"use strict";

const assert = require("assert");
const fs = require("fs");
const os = require("os");
const path = require("path");
const { createManifest, projectVersion } = require("../scripts/create-updater-manifest");
const { verifyManifest } = require("../scripts/verify-updater-manifest");

const releaseWorkflow = fs.readFileSync(
  path.join(__dirname, "..", ".github", "workflows", "release.yml"),
  "utf8",
);
assert.ok(
  !fs.existsSync(path.join(__dirname, "..", ".github", "workflows", "updater-e2e-release.yml")),
  "The legacy updater test must not create public releases",
);
const ciWorkflow = fs.readFileSync(
  path.join(__dirname, "..", ".github", "workflows", "ci.yml"),
  "utf8",
);
const readme = fs.readFileSync(path.join(__dirname, "..", "README.md"), "utf8");
const packageJson = JSON.parse(fs.readFileSync(path.join(__dirname, "..", "package.json"), "utf8"));
const tauriConfig = JSON.parse(fs.readFileSync(path.join(__dirname, "..", "src-tauri", "tauri.conf.json"), "utf8"));
const cargoToml = fs.readFileSync(path.join(__dirname, "..", "src-tauri", "Cargo.toml"), "utf8");
assert.strictEqual(packageJson.productName, "Codex Claude Usage");
assert.strictEqual(tauriConfig.productName, "Codex Claude Usage");
assert.match(cargoToml, /ProductName = "Codex Claude Usage"/);
const verifyCandidate = releaseWorkflow.indexOf("Verify candidate ref and version");
const installCandidate = releaseWorkflow.indexOf("npm ci --ignore-scripts");
assert.ok(verifyCandidate > -1 && installCandidate > verifyCandidate);
assert.match(releaseWorkflow, /workflow_dispatch:/);
assert.match(releaseWorkflow, /github\.ref == 'refs\/heads\/main'/);
assert.match(releaseWorkflow, /contents: read/);
assert.match(releaseWorkflow, /persist-credentials: false/);
assert.match(releaseWorkflow, /git diff --exit-code -- package-lock\.json src-tauri\/Cargo\.lock/);
const lockedInstallerCommand = "node ./node_modules/@tauri-apps/cli/tauri.js build --bundles nsis --config src-tauri/tauri.ci.conf.json -- --locked";
assert.ok(releaseWorkflow.includes(`run: ${lockedInstallerCommand}`));
assert.match(releaseWorkflow, /Get-FileHash -LiteralPath \$candidate -Algorithm SHA256/);
assert.match(releaseWorkflow, /steps\.candidate\.outputs\.artifact-id/);
assert.match(releaseWorkflow, /steps\.candidate\.outputs\.artifact-digest/);
assert.doesNotMatch(
  releaseWorkflow,
  /contents: write|id-token: write|pull_request_target:|workflow_run:|^\s+push:|^\s+environment:|\bsecrets\.|TAURI_SIGNING_PRIVATE_KEY|gh release|--clobber/m,
);
for (const workflow of [releaseWorkflow, ciWorkflow]) {
  for (const [, action] of workflow.matchAll(/^\s*uses: ([^\s#]+)/gm)) {
    assert.match(action, /@[0-9a-f]{40}$/i);
  }
}
assert.match(ciWorkflow, /test-and-build-windows:/);
assert.match(ciWorkflow, /persist-credentials: false/);
assert.match(
  readme,
  /href="https:\/\/github\.com\/Kyuhan1230\/ai-usage-monitor\/releases\/latest\/download\/Codex-Claude-Usage-Setup\.exe"><strong>Download for Windows<\/strong><\/a>/,
);
assert.strictEqual(
  packageJson.scripts["dist:ci"],
  "tauri build --bundles nsis --config src-tauri/tauri.ci.conf.json",
);
assert.ok(ciWorkflow.includes(`run: ${lockedInstallerCommand}`));
assert.doesNotMatch(ciWorkflow, /npm run dist -- --config/);

const root = fs.mkdtempSync(path.join(os.tmpdir(), "updater-manifest-"));
try {
  const version = projectVersion();
  const installer = path.join(root, `Codex-Claude-Usage-Setup-${version}.exe`);
  const signature = `${installer}.sig`;
  const manifest = path.join(root, "latest.json");
  fs.writeFileSync(installer, Buffer.from("signed-installer-fixture"));
  fs.writeFileSync(signature, "trusted-signature-fixture\n", "utf8");

  createManifest(signature, manifest, "업데이트 manifest 테스트");
  const result = verifyManifest(manifest, installer, signature, `v${version}`);
  assert.strictEqual(result.version, version);

  const changed = JSON.parse(fs.readFileSync(manifest, "utf8"));
  changed.platforms["windows-x86_64"].signature = "tampered";
  fs.writeFileSync(manifest, JSON.stringify(changed), "utf8");
  assert.throws(() => verifyManifest(manifest, installer, signature, `v${version}`), /signature/);
} finally {
  fs.rmSync(root, { recursive: true, force: true });
}

process.stdout.write("PASS updater manifest 생성과 변조 거부 계약을 검증했습니다.\n");
