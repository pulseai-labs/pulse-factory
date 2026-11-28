// The fixture server of d25: a Node `http` server on 127.0.0.1 that serves the built bundle (`PF_UI_DIR`)
// with the bridge's Content-Security-Policy and answers the bridge protocol of
// docs/contracts/ui-transport.md from `fixtures.ts` and the modules under `fixtures/`. It is test data for a rendering check: it stands in
// for the bridge's answers, and the journey lines d12, d19 and d23 keep the real controller, API and
// bridge. Its fake-ledger entry is `ui-screens-fixture-server` (channel `fake`).
//
// A route or verb with no fixture answers `bad_request` and is recorded in `unexpected`; the spec fails
// when any was recorded, naming it. A screen's state is a switch of this one server, not a second server.
import fs from "node:fs";
import http from "node:http";
import type { Socket } from "node:net";
import path from "node:path";
import type { NoticeRecord } from "@pulse-factory/api-client";
import {
  PAIRED,
  STATUS,
  UNREACHABLE_MESSAGE,
  agentsVerbs,
  chatVerbs,
  needsYouVerbs,
  projectsVerbs,
  settingsVerbs,
  shellVerbs,
  streamEvents,
} from "./fixtures";
import type { Verbs } from "./fixtures/verbs";

/**
 * `paired`: every screen. `unpaired`: `paired` answers null (3a). `unreachable`: `paired` and the first `status` answer,
 * and every call after them fails (3c): the app has learned the server's name and the time it was last reached, as on the Mac.
 */
export type Mode = "paired" | "unpaired" | "unreachable";

export interface FixtureServer {
  /** `http://127.0.0.1:<port>` */
  origin: string;
  setMode(mode: Mode): void;
  /** Every route or verb the page asked for that has no fixture, as `METHOD path`. */
  unexpected: string[];
  /**
   * The verb is held: its answer never comes until the mode is set again (12e, a press in flight). The
   * request is read and recorded, and the connection stays open.
   */
  hold(verb: string): void;
  /** The notices the stream sends after its request frame, as `notice_frame` events (12f). They hold the notice text and IDs only. */
  setNotices(notices: NoticeRecord[]): void;
  /** One more stream event to every stream that is open now, as a live frame (13e: the result of an arm; 13g: a wake). */
  emit(event: unknown): void;
  close(): Promise<void>;
}

/** The bridge's own header (`crates/pf-client/src/bridge.rs`). */
const CSP = "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'";

const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json",
  ".woff2": "font/woff2",
  ".woff": "font/woff",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".md": "text/markdown; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
};

/**
 * The verb table: the six fixture modules' `verbs`, merged. A verb that two modules answer fails at start,
 * naming it and both modules. A verb that is not in the table is `bad_request` (unless a test overlays it).
 */
function mergeVerbs(tables: Array<[module: string, verbs: Verbs]>): Verbs {
  const merged: Verbs = {};
  const owner = new Map<string, string>();
  for (const [module, table] of tables) {
    for (const [verb, answer] of Object.entries(table)) {
      const first = owner.get(verb);
      if (first !== undefined) throw new Error(`the verb "${verb}" is answered by two fixture modules: ${first} and ${module}`);
      owner.set(verb, module);
      merged[verb] = answer;
    }
  }
  return merged;
}

const VERBS: Verbs = mergeVerbs([
  ["shell", shellVerbs],
  ["chat", chatVerbs],
  ["needs-you", needsYouVerbs],
  ["agents", agentsVerbs],
  ["settings", settingsVerbs],
  ["projects", projectsVerbs],
]);

/**
 * A per-test change of the fixture answers: a verb name to a new answer, or to a function of the base answer
 * (`(base, args) => answer`; an answer is JSON, so a function is never an answer). A test calls it before it
 * loads the page, for example one more request in `requests`, a session in `working`, or a run with a
 * `project_id`. It holds for that test only: the spec clears it in `afterEach` with `clearOverlay`. A
 * round-3 item changes another module's value only through this, inside its own `describe` block.
 */
export type Overlay = Record<string, unknown>;

/** An overlay answer that is a refusal of the server, not a result (12e): `kind` is the wire's error kind. */
export class Refused {
  constructor(
    readonly kind: string,
    readonly message: string,
  ) {}
}

let overlays: Overlay = {};

export function overlay(patch: Overlay): void {
  overlays = { ...overlays, ...patch };
}

export function clearOverlay(): void {
  overlays = {};
}

/**
 * The answer of a verb: the overlay's when the test set one, else the table's (none when absent).
 * A plain patch is the answer and the table is not asked. A function patch receives the table's answer,
 * or `undefined` when the verb has no table entry or the entry has no answer for these args (it throws),
 * so a test can add what the table does not know, such as the detail of a request that only it opens.
 */
function answerOf(verb: string, args: unknown): { found: boolean; value?: unknown } {
  const base = VERBS[verb];
  if (!Object.hasOwn(overlays, verb)) return base === undefined ? { found: false } : { found: true, value: base(args) };
  const patch = overlays[verb];
  if (typeof patch !== "function") return { found: true, value: patch };
  let baseValue: unknown;
  if (base !== undefined) {
    try {
      baseValue = base(args);
    } catch {
      baseValue = undefined;
    }
  }
  return { found: true, value: (patch as (base: unknown, args: unknown) => unknown)(baseValue, args) };
}

function readBody(req: http.IncomingMessage): Promise<unknown> {
  return new Promise((resolve) => {
    const chunks: Buffer[] = [];
    req.on("data", (c: Buffer) => chunks.push(c));
    req.on("end", () => {
      try {
        resolve(chunks.length === 0 ? {} : JSON.parse(Buffer.concat(chunks).toString("utf8")));
      } catch {
        resolve({});
      }
    });
  });
}

export async function startFixtureServer(uiDir: string): Promise<FixtureServer> {
  const root = path.resolve(uiDir);
  let mode: Mode = "paired";
  // `unreachable` answers the first `status` (the one the connection makes at mount) and fails the rest. The
  // other calls wait for that answer, so the failures reach the page after it, in the same order on every run
  // (a failure that came first would be cleared by the answer, as an answer shows the server is reachable).
  let statusAnswered = false;
  let firstStatus: Promise<void>;
  let firstStatusDone: () => void;
  const resetFirstStatus = () => {
    statusAnswered = false;
    firstStatus = new Promise<void>((resolve) => {
      firstStatusDone = resolve;
    });
  };
  resetFirstStatus();
  const unexpected: string[] = [];
  const held = new Set<string>();
  let notices: NoticeRecord[] = [];
  const sockets = new Set<Socket>();
  const streams = new Set<http.ServerResponse>();

  const json = (res: http.ServerResponse, body: unknown) => {
    res.writeHead(200, { "content-type": "application/json", "cache-control": "no-store", "content-security-policy": CSP });
    res.end(JSON.stringify(body));
  };
  const ok = (res: http.ServerResponse, result: unknown) => json(res, { ok: true, result });
  const fail = (res: http.ServerResponse, kind: string, message: string) => json(res, { ok: false, error: { kind, message } });
  const unreachable = (res: http.ServerResponse) => fail(res, "unreachable", UNREACHABLE_MESSAGE);

  function stream(req: http.IncomingMessage, res: http.ServerResponse, url: URL) {
    res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store", "content-security-policy": CSP });
    const send = (event: unknown) => res.write(`data: ${JSON.stringify(event)}\n\n`);
    if (mode === "unreachable") {
      send({ event: "closed", error: { kind: "unreachable", message: UNREACHABLE_MESSAGE } });
    } else {
      const session = url.searchParams.get("session");
      const after = Number(url.searchParams.get("after") ?? "0");
      for (const event of streamEvents(session, Number.isFinite(after) ? after : 0)) {
        send(event);
        // The request frame is the `requests` answer of this test, so a test that replaces the list sees it
        // on the stream too (the page applies a snapshot from either).
        if (event.event === "request_frame" && Object.hasOwn(overlays, "requests")) {
          const list = answerOf("requests", {}).value as { requests: unknown[]; claim: unknown; grants?: unknown[] };
          const grants = list.grants === undefined ? {} : { grants: list.grants };
          send({ event: "request_frame", frame: { type: "requests", requests: list.requests, claim: list.claim, ...grants } });
        }
        if (event.event === "request_frame") {
          for (const notice of notices) send({ event: "notice_frame", frame: { type: "notice", notice } });
        }
      }
    }
    // The stream stays open until the page closes it.
    streams.add(res);
    req.on("close", () => {
      streams.delete(res);
      res.end();
    });
  }

  async function bridge(req: http.IncomingMessage, res: http.ServerResponse, url: URL) {
    const method = req.method ?? "GET";
    const route = `${method} ${url.pathname}`;
    if (route === "GET /bridge/paired") return ok(res, mode === "unpaired" ? null : PAIRED);
    if (mode === "unreachable" && route !== "POST /bridge/status") await firstStatus;
    if (route === "GET /bridge/stream") return stream(req, res, url);
    if (route === "POST /bridge/status") {
      if (mode === "unreachable" && statusAnswered) return unreachable(res);
      statusAnswered = true;
      // A test may change the status (13h: a server that runs macOS) with `overlay({ status })`.
      ok(res, Object.hasOwn(overlays, "status") ? overlays.status : STATUS);
      // The page has read the answer before the held calls fail: two responses on two connections can arrive in
      // either order, and a failure that the page read first would be cleared by the answer.
      setTimeout(firstStatusDone, 250);
      return;
    }
    const verb = /^\/bridge\/verbs\/([a-z][a-z_]*)$/.exec(url.pathname)?.[1];
    if (method === "POST" && verb !== undefined) {
      const args = await readBody(req);
      if (mode === "unreachable") return unreachable(res);
      // A held verb is read, then never answered: the sockets are destroyed when the server closes.
      if (held.has(verb)) return;
      try {
        const answer = answerOf(verb, args);
        if (!answer.found) {
          unexpected.push(`${route}`);
          return fail(res, "bad_request", `d25 has no fixture for the verb ${verb}`);
        }
        if (answer.value instanceof Refused) return fail(res, answer.value.kind, answer.value.message);
        return ok(res, answer.value);
      } catch (e) {
        unexpected.push(`${route} (${e instanceof Error ? e.message : String(e)})`);
        return fail(res, "bad_request", e instanceof Error ? e.message : "no fixture");
      }
    }
    unexpected.push(route);
    return fail(res, "bad_request", `d25 has no fixture for ${route}`);
  }

  function file(res: http.ServerResponse, url: URL) {
    const rel = decodeURIComponent(url.pathname === "/" ? "/index.html" : url.pathname);
    const target = path.resolve(root, `.${rel}`);
    if (target !== root && !target.startsWith(root + path.sep)) {
      res.writeHead(403).end();
      return;
    }
    fs.readFile(target, (err, data) => {
      if (err) {
        res.writeHead(404, { "content-type": "text/plain" }).end("not found");
        return;
      }
      res.writeHead(200, {
        "content-type": TYPES[path.extname(target)] ?? "application/octet-stream",
        "cache-control": "no-store",
        "content-security-policy": CSP,
      });
      res.end(data);
    });
  }

  const server = http.createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    if (url.pathname.startsWith("/bridge/")) {
      void bridge(req, res, url);
    } else if (req.method === "GET" || req.method === "HEAD") {
      file(res, url);
    } else {
      res.writeHead(405).end();
    }
  });
  server.on("connection", (socket) => {
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
  });
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const address = server.address();
  if (address === null || typeof address === "string") throw new Error("the fixture server has no address");

  return {
    origin: `http://127.0.0.1:${address.port}`,
    hold: (verb) => {
      held.add(verb);
    },
    setNotices: (next) => {
      notices = next;
    },
    emit: (event) => {
      for (const res of streams) res.write(`data: ${JSON.stringify(event)}\n\n`);
    },
    setMode: (next) => {
      mode = next;
      held.clear();
      resetFirstStatus();
    },
    unexpected,
    close: () =>
      new Promise<void>((resolve) => {
        for (const socket of sockets) socket.destroy();
        server.close(() => resolve());
      }),
  };
}
