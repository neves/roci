import { chmod } from "node:fs/promises";
import { join } from "node:path";
import { createSandbox, startFakeEndpoint, validRequest } from "./sandbox.ts";

const regions = Array.from({ length: 45 }, (_, i) => ({
  key: `R${i}`,
  name: `region-${i}-1`,
}));
await using sandbox = await createSandbox();
using endpoint = startFakeEndpoint({ body: regions });
const roci = Bun.env.ROCI_TEST_BIN ?? "target/release/roci";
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
  const arrival = requests.length
    ? endpoint.receivedAt.get(requests[0])
    : undefined;
  const requestMs = arrival === undefined ? undefined : (arrival - start) / 1e6;
  if (network && (requestMs === undefined || requestMs < 0 || requestMs > ms)) {
    throw new Error("Missing or invalid first-request timestamp");
  }
  return { ms, requestMs };
}

for (const network of [true, false]) {
  const binaries = (
    !network && Bun.argv.includes("--bun-control")
      ? ["target/bun-version", roci]
      : [roci]
  ).map((name) => ({ name, exit: [] as number[], request: [] as number[] }));
  console.log(network ? "iam region list" : "--version");
  for (let round = 0; round <= (check ? 0 : 100); round++) {
    for (let i = 0; i < binaries.length; i++) {
      const binary = binaries[(i + round) % binaries.length]!;
      const { ms, requestMs } = await measure(binary.name, network);
      binary.exit.push(ms);
      if (requestMs !== undefined) binary.request.push(requestMs);
    }
  }
  if (check) continue;
  console.log("binary | bytes | event | first (ms) | median (ms) | p95 (ms)");
  for (const binary of binaries) {
    for (const event of ["request", "exit"] as const) {
      const [first, ...samples] = binary[event];
      if (first === undefined) continue;
      samples.sort((a, b) => a - b);
      const median = (samples[49] + samples[50]) / 2;
      console.log(
        [
          binary.name,
          Bun.file(join(import.meta.dir, binary.name)).size,
          event,
          first.toFixed(3),
          median.toFixed(3),
          samples[94].toFixed(3),
        ].join(" | "),
      );
    }
  }
}

if (check) {
  const config = join(sandbox.home, "profiles");
  await Bun.write(
    config,
    (await Bun.file(sandbox.configFile).text()) +
      "\n[TEST]\nkey_file = ~/.oci/key.pem\n",
  );
  await chmod(config, 0o600);
  async function run(url?: string) {
    const proc = Bun.spawn(
      [
        join(import.meta.dir, roci),
        "iam",
        "region",
        "list",
        ...(url ? ["--endpoint", url] : []),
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
    { status: 302, body: "redirect" },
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
  await Bun.write(sandbox.keyFile, sandbox.pkcs8);
  empty.requests.splice(0);
  const pkcs8 = await run(empty.url);
  if (
    pkcs8.code !== 0 ||
    empty.requests.length !== 1 ||
    !validRequest(empty.requests[0]!, empty.url)
  )
    throw new Error("PKCS#8 signing failed");

  for (const [key, message] of [
    ["invalid key", "no items found"],
    [
      "-----BEGIN EC PRIVATE KEY-----\nAQID\n-----END EC PRIVATE KEY-----\n",
      "expected an RSA private key",
    ],
    [
      "-----BEGIN RSA PRIVATE KEY-----\nAQID\n-----END RSA PRIVATE KEY-----\n",
      "invalid RSA private key",
    ],
  ] as const) {
    await Bun.write(sandbox.keyFile, key);
    const failed = await run(endpoint.url);
    if (
      failed.code !== 1 ||
      failed.out ||
      !failed.err.includes(message) ||
      endpoint.requests.length
    )
      throw new Error(
        "Expected key failure before sending a request: " + failed.err,
      );
  }
  // No credentials in these profiles, so neither invocation can reach the network.
  for (const [region, error] of [
    ["bad/region", "invalid region"],
    ["us-ashburn-1", "missing config value tenancy"],
  ] as const) {
    await Bun.write(config, `[TEST]\nregion=${region}\n`);
    const failed = await run();
    if (failed.code !== 1 || failed.out || !failed.err.includes(error))
      throw new Error("Unexpected region validation: " + failed.err);
  }
  console.log("All checks passed");
}
