#!/usr/bin/env node
const { spawnSync } = require("node:child_process");
const { version } = require("./package.json");
const { platform, arch } = process;
const libc = platform === "linux"
  ? (process.report.getReport().header.glibcVersionRuntime ? "" : "-musl")
  : "";
const os = { win32: "windows", darwin: "darwin", linux: "linux" }[platform];
const name = `@neves/roci-${os}-${arch}${libc}`;

try {
  const metadata = require(`${name}/package.json`);
  if (metadata.version !== version) {
    throw new Error(`Expected ${name}@${version}, got ${metadata.version}`);
  }
  const result = spawnSync(require.resolve(name), process.argv.slice(2), { stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.signal) process.kill(process.pid, result.signal);
  process.exitCode = result.status ?? 1;
} catch (error) {
  if (error.code === "MODULE_NOT_FOUND") {
    console.error(`roci: ${name}@${version} is unavailable. Install roci-cli with optional dependencies on a supported platform.`);
  } else {
    console.error(`roci: ${error.message}`);
  }
  process.exitCode = 1;
}
