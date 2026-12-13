import { expect, test } from "bun:test";
import { startFakeEndpoint } from "./sandbox.ts";

test("each request timestamp precedes the response and belongs to its own launch", async () => {
  using endpoint = startFakeEndpoint({ body: [] });
  for (let i = 0; i < 2; i++) {
    const start = Bun.nanoseconds();
    await (await fetch(endpoint.url)).text();
    const end = Bun.nanoseconds();
    const request = endpoint.requests.shift()!;
    const received = endpoint.receivedAt.get(request)!;
    expect(received).toBeGreaterThanOrEqual(start);
    expect(received).toBeLessThanOrEqual(end);
  }
});
