import { createHash, generateKeyPairSync, verify } from "node:crypto";
import { chmod, mkdir, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

const { privateKey, publicKey } = generateKeyPairSync("rsa", {
  modulusLength: 2048,
});
const fingerprint = createHash("md5")
  .update(publicKey.export({ type: "spki", format: "der" }))
  .digest("hex")
  .match(/../g)!
  .join(":");
const user = "ocid1.user.oc1..test";
const tenancy = "ocid1.tenancy.oc1..test";

export async function createSandbox() {
  const home = await mkdtemp(join(tmpdir(), "roci-"));
  const dir = join(home, ".oci");
  const configFile = join(dir, "config");
  const keyFile = join(dir, "key.pem");
  const cleanup = () => rm(home, { recursive: true, force: true });
  try {
    await mkdir(dir, { mode: 0o700 });
    const key = privateKey.export({ type: "pkcs1", format: "pem" });
    await Bun.write(keyFile, key + "OCI_API_KEY\n", { mode: 0o600 });
    await Bun.write(
      configFile,
      `[DEFAULT]
user=${user}
tenancy=${tenancy}
fingerprint=${fingerprint}
region=us-ashburn-1
key_file=${keyFile}
`,
      { mode: 0o600 },
    );
    await chmod(keyFile, 0o600);
    await chmod(configFile, 0o600);
    return {
      home,
      configFile,
      keyFile,
      encryptedKey: (type: "pkcs8" | "pkcs1") =>
        privateKey.export({
          type,
          format: "pem",
          cipher: "aes-256-cbc",
          passphrase: "ephemeral",
        }) + "OCI_API_KEY\n",
      pkcs8: privateKey.export({ type: "pkcs8", format: "pem" }),
      env: {
        HOME: home,
        USERPROFILE: home,
        LLVM_PROFILE_FILE: Bun.env.LLVM_PROFILE_FILE,
      },
      [Symbol.asyncDispose]: cleanup,
    };
  } catch (error) {
    await cleanup();
    throw error;
  }
}

export function startFakeEndpoint(reply: { body: unknown; status?: number }) {
  const requests: Request[] = [];
  const receivedAt = new WeakMap<Request, number>();
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch(request) {
      const timestamp = Bun.nanoseconds();
      const captured = request.clone();
      receivedAt.set(captured, timestamp);
      requests.push(captured);
      const body =
        typeof reply.body === "string"
          ? reply.body
          : JSON.stringify(reply.body);
      return new Response(body, {
        status: reply.status ?? 200,
        headers: { "content-type": "application/json" },
      });
    },
  });
  return {
    url: `http://127.0.0.1:${server.port}`,
    requests,
    receivedAt,
    [Symbol.dispose]() {
      server.stop(true);
    },
  };
}

export function validRequest(req: Request, origin: string) {
  const path = "/20160918/regions";
  const headers = req.headers;
  const auth = headers.get("authorization") ?? "";
  const fields = Object.fromEntries(
    Array.from(auth.matchAll(/(\w+)="([^"]+)"/g), (m) => [m[1], m[2]]),
  );
  const date = headers.get("date");
  const host = new URL(origin).host;
  return (
    req.method === "GET" &&
    req.url === origin + path &&
    headers.get("host") === host &&
    date !== null &&
    Number.isFinite(Date.parse(date)) &&
    headers.get("accept") === "application/json" &&
    headers.get("content-type") === "application/json" &&
    headers.get("opc-client-retries") === "true" &&
    auth.startsWith("Signature ") &&
    fields.version === "1" &&
    fields.algorithm === "rsa-sha256" &&
    fields.keyId === `${tenancy}/${user}/${fingerprint}` &&
    fields.headers === "date (request-target) host" &&
    !!fields.signature &&
    verify(
      "sha256",
      Buffer.from(
        `date: ${date}\n(request-target): get ${path}\nhost: ${host}`,
      ),
      publicKey,
      Buffer.from(fields.signature, "base64"),
    )
  );
}
