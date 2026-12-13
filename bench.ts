import { join } from "node:path";
import { createSandbox, startFakeEndpoint, validRequest } from "./sandbox.ts";

const regions = Array.from({ length: 45 }, (_, i) => ({
  key: `R${i}`,
  name: `region-${i}-1`,
}));
await using sandbox = await createSandbox();
using endpoint = startFakeEndpoint({ body: regions });
const roci = "target/release/roci";
const check = Bun.argv.includes("--check");

async function measure(name: string, network: boolean) {
  const path = join(import.meta.dir, name);
  const args = network
    ? ["iam", "region", "list", "--endpoint", endpoint.url]
    : ["--version"];
  const start = Bun.nanoseconds();
  const proc = Bun.spawn([path, ...args], {
    env: sandbox.env,
    stdin: "ignore",
    stdout: "pipe",
    stderr: "pipe",
    timeout: 10000,
  });
  const [exitCode, stdout, stderr] = await Promise.all([
    proc.exited,
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
  ]);
  const ms = (Bun.nanoseconds() - start) / 1e6;
  const requests = endpoint.requests.splice(0);
  const expected = network
    ? JSON.stringify({ data: regions }, null, 2) + "\n"
    : "3.98.0\n";
  if (exitCode !== 0 || stderr || stdout !== expected)
    throw new Error(
      `${path} exited ${exitCode}: ${stderr} ${stdout.slice(0, 160)}`,
    );
  if (
    requests.length !== (network ? 1 : 0) ||
    requests.some((req) => !validRequest(req, endpoint.url))
  ) {
    throw new Error(`${path} request or signature mismatch`);
  }
  return ms;
}

for (const network of [true, false]) {
  const binaries = (
    !network && Bun.argv.includes("--bun-control")
      ? ["target/bun-version", roci]
      : [roci]
  ).map((name) => ({ name, samples: [] as number[] }));
  console.log(network ? "iam region list" : "--version");
  for (let round = 0; round <= (check ? 0 : 100); round++) {
    for (let i = 0; i < binaries.length; i++) {
      const binary = binaries[(i + round) % binaries.length]!;
      binary.samples.push(await measure(binary.name, network));
    }
  }
  if (check) continue;
  console.log("binary | bytes | first (ms) | median (ms) | p95 (ms)");
  for (const { name, samples } of binaries) {
    const first = samples.shift()!;
    samples.sort((a, b) => a - b);
    const median = (samples[49]! + samples[50]!) / 2;
    console.log(
      [
        name,
        Bun.file(join(import.meta.dir, name)).size,
        first.toFixed(3),
        median.toFixed(3),
        samples[94]!.toFixed(3),
      ].join(" | "),
    );
  }
}

if (check) {
  const config = join(sandbox.home, "profiles");
  await Bun.write(
    config,
    (await Bun.file(sandbox.configFile).text()) +
      "\n[TEST]\nkey_file = ~/.oci/key.pem\n",
  );
  async function run(url: string) {
    const proc = Bun.spawn(
      [
        join(import.meta.dir, roci),
        "iam",
        "region",
        "list",
        "--endpoint",
        url,
        "--profile",
        "TEST",
        "--config-file",
        config,
      ],
      { env: sandbox.env, stdout: "pipe", stderr: "pipe", timeout: 10000 },
    );
    const [code, out, err] = await Promise.all([
      proc.exited,
      new Response(proc.stdout).text(),
      new Response(proc.stderr).text(),
    ]);
    return { code, out, err };
  }
  using empty = startFakeEndpoint({ body: [] });
  const result = await run(empty.url);
  if (
    result.code !== 0 ||
    result.out ||
    result.err ||
    empty.requests.length !== 1 ||
    !validRequest(empty.requests[0]!, empty.url)
  )
    throw new Error("Empty list or profile mismatch");
  for (const reply of [
    { status: 403, body: { message: "denied" } },
    { body: "invalid JSON" },
  ]) {
    using invalid = startFakeEndpoint(reply);
    const result = await run(invalid.url);
    if (
      result.code !== 1 ||
      result.out ||
      !result.err ||
      invalid.requests.length !== 1
    )
      throw new Error("Expected a request and a failure");
  }
  await Bun.write(sandbox.keyFile, "invalid key");
  const failed = await run(endpoint.url);
  if (
    failed.code !== 1 ||
    failed.out ||
    !failed.err ||
    endpoint.requests.length
  )
    throw new Error("Expected signing to fail before sending a request");
  console.log("All checks passed");
}
