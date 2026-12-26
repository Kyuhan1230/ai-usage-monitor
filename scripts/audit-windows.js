"use strict";

// Send only registry crate names and versions. Include Windows build and dev dependencies.
const { execFileSync } = require("node:child_process");
const { setTimeout: delay } = require("node:timers/promises");
const target = "x86_64-pc-windows-msvc";
const tree = execFileSync("cargo", [
  "tree", "--locked", "--manifest-path", "src-tauri/Cargo.toml",
  "--target", target, "--prefix", "none", "--format", "{p}", "--edges", "normal,build,dev",
], { encoding: "utf8" });

const queries = [];
for (const line of new Set(tree.replace(/ \(\*\)/g, "").split(/\r?\n/))) {
  const match = /^([\w-]+) v([0-9][0-9a-zA-Z.+-]*)$/.exec(line);
  if (match) queries.push({ package: { name: match[1], ecosystem: "crates.io" }, version: match[2] });
}
if (!queries.some(q => q.package.name === "tauri")) throw new Error("Missing Windows dependency tree");

async function check() {
  for (let attempt = 0; attempt < 3; attempt++) {
    try {
      const response = await fetch("https://api.osv.dev/v1/querybatch", {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ queries }), signal: AbortSignal.timeout(30000),
      });
      if (!response.ok) throw new Error("OSV returned " + response.status);
      const { results } = await response.json();
      if (!Array.isArray(results) || results.length !== queries.length) throw new Error("Incomplete OSV response");
      return results;
    } catch (error) {
      if (attempt === 2) throw error;
      await delay(2000 * (attempt + 1));
    }
  }
}

check().then(results => {
  let failures = 0;
  results.forEach((result, index) => {
    if (result.next_page_token) throw new Error("Additional advisory results require review");
    const { package: pkg, version } = queries[index];
    for (const { id } of result.vulns || []) {
      console.log("Review required", pkg.name, version, id);
      failures++;
    }
  });
  console.log("Windows registry packages checked", queries.length);
  if (failures) process.exitCode = 1;
}).catch(error => {
  console.error(error.message);
  process.exitCode = 1;
});
