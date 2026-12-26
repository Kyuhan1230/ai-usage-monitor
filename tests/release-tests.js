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
assert(!fs.existsSync(path.join(__dirname, "..", ".github", "workflows", "updater-e2e-release.yml")));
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
assert.match(releaseWorkflow, /Codex Claude Usage \$version/);
assert.match(releaseWorkflow, /Codex-Claude-Usage-Setup-\$version\.exe/);
assert.match(releaseWorkflow, /release-assets\/Codex-Claude-Usage-Setup\.exe/);
assert.match(
  releaseWorkflow,
  /gh release upload \$env:RELEASE_TAG \$installer \$directInstaller \$signature \$manifest --clobber/,
);
assert.match(
  releaseWorkflow,
  /gh release create \$env:RELEASE_TAG \$installer \$directInstaller \$signature \$manifest --draft/,
);
assert.match(releaseWorkflow, /"Codex-Claude-Usage-Setup\.exe",/);
assert.match(releaseWorkflow, /releases\/latest\/download\/\$assetName/);
assert.match(releaseWorkflow, /Latest release is missing direct installer asset/);
assert.match(releaseWorkflow, /Published direct installer was not ready after retries/);
assert.match(
  readme,
  /href="https:\/\/github\.com\/Kyuhan1230\/ai-usage-monitor\/releases\/latest\/download\/Codex-Claude-Usage-Setup\.exe"><strong>Download for Windows<\/strong><\/a>/,
);
assert.match(releaseWorkflow, /Authenticode 코드 서명이 적용되지 않았습니다/);
assert.match(releaseWorkflow, /v1\.1\.1 사용자는 현재 릴리스 설치 파일을 한 번 직접 내려받아 설치/);
assert.match(releaseWorkflow, /--notes \$releaseNotice --generate-notes/);
assert.match(releaseWorkflow, /Invoke-RestMethod/);
assert.match(releaseWorkflow, /\$candidate\.version -eq \$version/);
assert.match(releaseWorkflow, /Published manifest signature is empty/);
assert.doesNotMatch(releaseWorkflow, /\$response\.Content \| ConvertFrom-Json/);
assert.match(releaseWorkflow, /group: release-publication/);
assert.match(releaseWorkflow, /environment: production-release/);
assert.match(releaseWorkflow, /RELEASE_TAG: \$\{\{ github\.ref_name \}\}/);
assert.strictEqual(
  (releaseWorkflow.match(/\$\{\{ github\.ref_name \}\}/g) || []).length,
  1,
);
assert.match(releaseWorkflow, /Draft release hash mismatch/);
assert.match(releaseWorkflow, /gh release download/);
assert.match(releaseWorkflow, /Post-publish canary/);
const build = releaseWorkflow.split("\n  build:")[1].split("\n  sign:")[0];
const sign = releaseWorkflow.split("\n  sign:")[1].split("\n  verify:")[0];
const verify = releaseWorkflow.split("\n  verify:")[1].split("\n  publish:")[0];
const publish = releaseWorkflow.split("\n  publish:")[1];
assert.doesNotMatch(build + verify + publish, /TAURI_SIGNING_PRIVATE_KEY/);
assert.doesNotMatch(sign, /actions\/checkout|npm (ci|run)|cargo |contents: write/);
assert.match(sign, /TAURI_SIGNING_PRIVATE_KEY:/);
assert.match(sign, /--app-version/);
assert.match(sign, /Get-FileHash unsigned\/candidate.exe/);
const signer = require("../package-lock.json").packages["node_modules/@tauri-apps/cli-win32-x64-msvc"];
assert(sign.includes(signer.integrity.replace("sha512-", "")) && sign.includes(signer.resolved));
assert.match(verify, /verify_updater_signature.exe src-tauri\/tauri.conf.json \$installer \$signature \$version/);
assert.match(verify, /verify-updater-manifest.js/);
assert.doesNotMatch(build + verify + sign, /contents: write/);
assert.doesNotMatch(publish, /checkout|npm |cargo /);
assert.match(publish, /contents: write/);
assert.match(publish, /needs.build.outputs.sha256/);
assert.match(publish, /needs.verify.outputs.assets/);
for (const workflow of [releaseWorkflow, ciWorkflow]) {
  assert.match(workflow, /npm ci --ignore-scripts/);
  assert.match(workflow, /npm run audit:windows/);
  assert.match(workflow, /npm run test:signatures/);
  assert.match(workflow, /tauri.ci.conf.json -- --locked/);
  for (const action of workflow.matchAll(/uses: (\S+)/g)) assert.match(action[1], /@[a-f0-9]{40}$/);
}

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
