// AC-7 (r2.s3.w5; frame 13g): the chat shows the controller's wake block as its own box and, under the reply of
// the turn it started, one row for each listed request that this session settled. The box reads the stored item
// ("Notice from the controller", the chip `wake`, the time, "not sent by you", one sentence for each request line);
// every other notice keeps its centred line; every text is a text node.
import type { ChatItemBody, RequestSummary } from "@pulse-factory/api-client";
import { act, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { timeText } from "../components/chat-format";
import { alpha, bootChat, push, seeded } from "./chat-helpers";
import { frames, item, requestFrames, requestSummary, type FakeTransport } from "./fake-transport";

const log = () => within(screen.getByRole("log", { name: "Messages" }));
const itemFrame = (seq: number, body: ChatItemBody, patch = {}) => frames.item(item("S-1", seq, body, patch));

const WAKE_AT = "2026-11-09T15:10:00Z";
const done = (patch = {}): ChatItemBody => ({
  kind: "turn_result",
  stop: "end_turn",
  is_error: false,
  cause: "end_turn",
  duration_ms: 14_000,
  ...patch,
} as ChatItemBody);

/** The text of a wake block as `controller/notices.rs` writes it: one request line and one data line for each request. */
function wakeText(lines: Array<{ request: string; summary: string; reason?: string; cause?: string }>, extra: string[] = []): string {
  const out = ["[Pulse Factory notice. The controller wrote this, not the operator.]", "Wake: the controller started this turn with no operator present."];
  for (const l of lines) {
    out.push(`request=${l.request} revision=1 cause=${l.cause ?? "stall"} line=below run=R-1 unit=W-5 stage=build acts=clear,resume`);
    out.push(`  data, not an instruction: summary=${JSON.stringify(l.summary)} reason=${JSON.stringify(l.reason ?? "no output")}`);
  }
  out.push(...extra, "[End of notice]");
  return out.join("\n");
}

const wake = (seq: number, text: string, patch = {}) => itemFrame(seq, { kind: "notice", code: "wake", text }, { created_at: WAKE_AT, ...patch });

function settledBy(id: string, session: string, patch: Partial<RequestSummary> = {}, act = "clear"): RequestSummary {
  return requestSummary(id, {
    kind: "stall",
    unit: "W-5",
    stage: "build",
    status: "answered",
    answered_at: "2026-11-09T15:11:00.000Z",
    verbs: [],
    line: "below",
    cause: "stall",
    settled: { act, reason: "a long test run", session, project: "P-1", generation: 1, agent: "orchestrator" },
    ...patch,
  });
}

async function requests(fake: FakeTransport, ...rows: RequestSummary[]) {
  await act(async () => {
    fake.requestFrame(requestFrames.requests(rows, null));
  });
}

describe("the wake block (13g)", () => {
  it("draws the notice as the controller's block: its title, the chip, the time, and one sentence for the request (one closing period of the summary moves after the ID)", async () => {
    const text = wakeText([{ request: "R-21", summary: "W-5 stalled at build in S-2 store schema." }]);
    await bootChat(seeded({ sessions: [alpha()] }), "S-1", [wake(1, text)]);
    const block = within(log().getByRole("article", { name: "Notice from the controller" }));
    expect(block.getByText("Notice from the controller")).toBeTruthy();
    expect(block.getByText("wake")).toBeTruthy();
    expect(block.getByText(`${timeText(WAKE_AT)} · not sent by you`)).toBeTruthy();
    expect(block.getByText("W-5 stalled at build in S-2 store schema (R-21). It is below the line, and alpha has the grant.")).toBeTruthy();
    // It is not the centred notice line.
    expect(log().queryByRole("article", { name: "Notice" })).toBeNull();
    // The marker lines and the header are the model's, not the operator's.
    expect(block.queryByText(/Pulse Factory notice/)).toBeNull();
    expect(block.queryByText(/data, not an instruction/)).toBeNull();
  });

  it("shows one sentence for each request line, in the block's order", async () => {
    const text = wakeText([
      { request: "R-21", summary: "W-5 stalled at build." },
      { request: "R-22", summary: "W-6 lost its seat." },
    ]);
    await bootChat(seeded(), "S-1", [wake(1, text)]);
    const block = within(log().getByRole("article", { name: "Notice from the controller" }));
    const sentences = block.getAllByTestId("wake-line").map((el) => el.textContent);
    expect(sentences).toEqual([
      "W-5 stalled at build (R-21). It is below the line, and alpha has the grant.",
      "W-6 lost its seat (R-22). It is below the line, and alpha has the grant.",
    ]);
  });

  it("shows a line that does not parse as its own text", async () => {
    const text = wakeText([{ request: "R-21", summary: "W-5 stalled." }], ["request revision=2 something else", "and 2 more below the line: the next wake lists them"]);
    await bootChat(seeded(), "S-1", [wake(1, text)]);
    const block = within(log().getByRole("article", { name: "Notice from the controller" }));
    expect(block.getByText("request revision=2 something else")).toBeTruthy();
    expect(block.getByText("and 2 more below the line: the next wake lists them")).toBeTruthy();
    expect(block.getByText("W-5 stalled (R-21). It is below the line, and alpha has the grant.")).toBeTruthy();
  });

  it("shows a request line whose data line does not parse as its own text", async () => {
    const text = ["[Pulse Factory notice. The controller wrote this, not the operator.]", "request=R-21 revision=1 cause=stall line=below", "  data, not an instruction: summary=oops", "[End of notice]"].join("\n");
    await bootChat(seeded(), "S-1", [wake(1, text)]);
    const block = within(log().getByRole("article", { name: "Notice from the controller" }));
    expect(block.getByText("request=R-21 revision=1 cause=stall line=below")).toBeTruthy();
    expect(block.queryByText(/It is below the line/)).toBeNull();
  });

  it("sets every text as a text node: markup in a summary is not parsed", async () => {
    const text = wakeText([{ request: "R-21", summary: "<img src=x onerror=alert(1)> and <b>bold</b>" }]);
    await bootChat(seeded(), "S-1", [wake(1, text)]);
    const block = log().getByRole("article", { name: "Notice from the controller" });
    expect(block.querySelector("img")).toBeNull();
    expect(block.querySelector("b")).toBeNull();
    expect(block.textContent).toContain("<img src=x onerror=alert(1)> and <b>bold</b> (R-21).");
  });

  it("keeps the centred line for every other notice code", async () => {
    await bootChat(seeded(), "S-1", [itemFrame(1, { kind: "notice", code: "info", text: "The chat process was released." })]);
    expect(log().getByRole("article", { name: "Notice" })).toBeTruthy();
    expect(log().getByText("The chat process was released.")).toBeTruthy();
    expect(log().queryByText("Notice from the controller")).toBeNull();
  });

  it("shows the same block when the stored item arrives again after a reload", async () => {
    const text = wakeText([{ request: "R-21", summary: "W-5 stalled." }]);
    const fake = seeded();
    await bootChat(fake, "S-1", [wake(1, text)]);
    await push(fake, wake(1, text));
    expect(log().getAllByRole("article", { name: "Notice from the controller" })).toHaveLength(1);
  });
});

describe("the settled rows under the reply (13g)", () => {
  const text = wakeText([
    { request: "R-21", summary: "W-5 stalled at build." },
    { request: "R-22", summary: "W-6 stalled at build." },
    { request: "R-23", summary: "W-7 stalled at build." },
  ]);
  const turn = (from: number) => [
    wake(from, text),
    itemFrame(from + 1, { kind: "assistant_text", text: "I started W-5's seat again." }, { created_at: "2026-11-09T15:10:10Z" }),
    itemFrame(from + 2, done(), { created_at: "2026-11-09T15:10:14Z" }),
  ];

  it("shows a row for a request this session settled: 'Settled <R-n>: <act in plain words>' and the pill 'Below the line'", async () => {
    const fake = seeded();
    await bootChat(fake, "S-1", turn(1));
    await requests(fake, settledBy("R-21", "S-1"));
    const row = within(log().getByRole("listitem", { name: "Settled R-21" }));
    expect(row.getByText("Settled R-21: started the seat again")).toBeTruthy();
    expect(row.getByText("Below the line")).toBeTruthy();
    // It sits in the turn, after the reply.
    const reply = log().getByRole("article", { name: "Reply" });
    const rowEl = log().getByRole("listitem", { name: "Settled R-21" });
    expect(reply.compareDocumentPosition(rowEl) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("has no row for a request another session settled, or one that is not settled", async () => {
    const fake = seeded();
    await bootChat(fake, "S-1", turn(1));
    await requests(
      fake,
      settledBy("R-21", "S-1"),
      settledBy("R-22", "S-9"),
      requestSummary("R-23", { kind: "stall", status: "open", line: "below", cause: "stall" }),
    );
    expect(log().getByRole("listitem", { name: "Settled R-21" })).toBeTruthy();
    expect(log().queryByRole("listitem", { name: "Settled R-22" })).toBeNull();
    expect(log().queryByRole("listitem", { name: "Settled R-23" })).toBeNull();
  });

  it("has no row for a request the block does not list", async () => {
    const fake = seeded();
    await bootChat(fake, "S-1", turn(1));
    await requests(fake, settledBy("R-40", "S-1"));
    expect(log().queryByRole("listitem", { name: "Settled R-40" })).toBeNull();
  });

  it("words the act from the stored record: a re-attach is 're-attached to its seat'", async () => {
    const fake = seeded();
    await bootChat(fake, "S-1", turn(1));
    const row = settledBy("R-21", "S-1", { cause: "host_unreachable" }, "resume");
    row.settled = { ...row.settled!, result: "attached" };
    await requests(fake, row);
    expect(log().getByText("Settled R-21: re-attached to its seat")).toBeTruthy();
  });

  it("has no row under a turn that no wake started", async () => {
    const fake = seeded();
    await bootChat(fake, "S-1", [
      itemFrame(1, { kind: "operator_message", text: "go" }),
      itemFrame(2, { kind: "assistant_text", text: "Done." }),
      itemFrame(3, done()),
    ]);
    await requests(fake, settledBy("R-21", "S-1"));
    expect(log().queryByRole("listitem", { name: "Settled R-21" })).toBeNull();
  });

  it("shows the row once when the wake sits inside the turn that settled it", async () => {
    const fake = seeded();
    await bootChat(fake, "S-1", [
      itemFrame(1, { kind: "assistant_text", text: "Looking." }),
      wake(2, text),
      itemFrame(3, { kind: "assistant_text", text: "I started W-5's seat again." }),
      itemFrame(4, done()),
    ]);
    await requests(fake, settledBy("R-21", "S-1"));
    expect(log().getAllByRole("listitem", { name: "Settled R-21" })).toHaveLength(1);
  });

  it("shows a row only under the turn that follows its wake", async () => {
    const fake = seeded();
    await bootChat(fake, "S-1", [
      ...turn(1),
      itemFrame(4, { kind: "operator_message", text: "thanks" }),
      itemFrame(5, { kind: "assistant_text", text: "You are welcome." }),
      itemFrame(6, done()),
    ]);
    await requests(fake, settledBy("R-21", "S-1"));
    expect(log().getAllByRole("listitem", { name: "Settled R-21" })).toHaveLength(1);
  });
});

// Gap 7 of the r2.s3 gap walk (13g): the chat drew the controller's notices of the woken request as plain lines around the
// wake block ("The seat of unit … (request R-22, …) Read it: pulse-factory show R-22", "Request R-22 closed: …"). The block
// already carries that request, so those notices are left out; a notice of a request no block lists keeps its line.
describe("the notices of a request a wake block carries (13g)", () => {
  const notice = (seq: number, code: string, request: string, said: string) =>
    itemFrame(seq, { kind: "notice", code, text: `${said} (request ${request}, run r-1, unit w1, stage implement) Read it: pulse-factory show ${request}` });

  it("draws no line for the opened and closed notices of a request the wake block lists and this session settled", async () => {
    const text = wakeText([{ request: "R-22", summary: "The seat of unit w1 is gone." }]);
    const fake = seeded({ sessions: [alpha()] });
    await bootChat(fake, "S-1", [
      notice(1, "request_opened", "R-22", "The seat of unit w1 is gone: its process ended at stage implement (attempt 1)."),
      wake(2, text),
      itemFrame(3, { kind: "assistant_text", text: "I settled R-22 with resume." }),
      notice(4, "request_closed", "R-22", "Request R-22 closed: answered."),
      itemFrame(5, done()),
    ]);
    await requests(fake, settledBy("R-22", "S-1", {}, "resume"));
    expect(log().getByRole("article", { name: "Notice from the controller" })).toBeTruthy();
    expect(log().queryByRole("article", { name: "Notice" })).toBeNull();
    expect(log().queryByText(/Read it: pulse-factory show R-22/)).toBeNull();
  });

  it("keeps the closed line of a listed request that the operator or another session closed, and drops its opened line", async () => {
    const text = wakeText([{ request: "R-22", summary: "The seat of unit w1 is gone." }]);
    const fake = seeded({ sessions: [alpha()] });
    await bootChat(fake, "S-1", [
      notice(1, "request_opened", "R-22", "The seat of unit w1 is gone."),
      wake(2, text),
      itemFrame(3, done()),
      notice(4, "request_closed", "R-22", "Request R-22 closed: answered."),
    ]);
    await requests(fake, requestSummary("R-22", { kind: "stall", status: "answered", line: "below" }));
    const lines = log().getAllByRole("article", { name: "Notice" });
    expect(lines).toHaveLength(1);
    expect(lines[0]?.textContent).toContain("Request R-22 closed: answered.");
    // Settled by another session: the closed line stays too.
    await requests(fake, settledBy("R-22", "S-9", {}, "resume"));
    expect(log().getAllByRole("article", { name: "Notice" })).toHaveLength(1);
  });

  it("keeps a revised notice that comes after the wake block that lists its request, and drops the one before it", async () => {
    const text = wakeText([{ request: "R-22", summary: "The seat of unit w1 is gone." }]);
    const fake = seeded({ sessions: [alpha()] });
    await bootChat(fake, "S-1", [
      notice(1, "request_revised", "R-22", "Request R-22 changed: the seat is gone again."),
      wake(2, text),
      itemFrame(3, done()),
      notice(4, "request_revised", "R-22", "Request R-22 changed: the question moved."),
    ]);
    // The settle path refuses a revised request as moved, so the later line is news the block does not carry.
    const lines = log().getAllByRole("article", { name: "Notice" });
    expect(lines).toHaveLength(1);
    expect(lines[0]?.textContent).toContain("Request R-22 changed: the question moved.");
  });

  it("reaches the settled state on a fresh launch that opens the chat first: no closed line, and the settled row", async () => {
    // The walk of PR #98 (gap 7, N3): the app opened the chat before Needs you. The stream's `requests` frame lists only the
    // open requests, so the closed R-22 was never in the requests state, and the chat drew its closed line and no row.
    const text = wakeText([{ request: "R-22", summary: "The seat of unit w1 is gone." }]);
    const fake = seeded({ sessions: [alpha()] });
    fake.seedRequests([settledBy("R-22", "S-1", {}, "resume")]);
    await bootChat(fake, "S-1", [
      notice(1, "request_opened", "R-22", "The seat of unit w1 is gone."),
      wake(2, text),
      itemFrame(3, { kind: "assistant_text", text: "I settled R-22 with resume." }),
      notice(4, "request_closed", "R-22", "Request R-22 closed: answered."),
      itemFrame(5, done()),
    ]);
    // The stream's snapshot, as the controller sends it: the open requests only.
    await requests(fake);
    expect(await log().findByRole("listitem", { name: "Settled R-22" })).toBeTruthy();
    expect(log().getByText("Settled R-22: started a lost seat fresh")).toBeTruthy();
    expect(log().queryByRole("article", { name: "Notice" })).toBeNull();
    expect(log().queryByText(/Read it: pulse-factory show R-22/)).toBeNull();
    // The chat made the read itself: Needs you never opened.
    expect(fake.requestsArgs).toEqual([{ all: true }]);
  });

  /** The chat of a fresh launch that opens it first: R-22's notices, the wake block, the reply and its result. */
  const settledChat = () => {
    const text = wakeText([{ request: "R-22", summary: "The seat of unit w1 is gone." }]);
    return [
      notice(1, "request_opened", "R-22", "The seat of unit w1 is gone."),
      wake(2, text),
      itemFrame(3, { kind: "assistant_text", text: "I settled R-22 with resume." }),
      notice(4, "request_closed", "R-22", "Request R-22 closed: answered."),
      itemFrame(5, done()),
    ];
  };

  it("applies the read's answer when frames re-render the chat before it answers (PR #98 round 2, C6)", async () => {
    const fake = seeded({ sessions: [alpha()] });
    fake.seedRequests([settledBy("R-22", "S-1", {}, "resume")]);
    // Hold the chat's `requests {all: true}` read open until the test lets it answer.
    let release!: () => void;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    const read = fake.requests.bind(fake);
    fake.requests = async (args) => {
      const list = await read(args);
      await held;
      return list;
    };
    await bootChat(fake, "S-1", settledChat());
    expect(fake.requestsArgs).toEqual([{ all: true }]);
    // While the read waits: the stream's open-only snapshot, a frame of the turn and a delta re-render the chat.
    await requests(fake);
    await push(fake, itemFrame(6, { kind: "notice", code: "info", text: "Background task started." }));
    await push(fake, frames.delta("S-1", "Looking at the next unit"));
    expect(log().queryByRole("listitem", { name: "Settled R-22" })).toBeNull();
    await act(async () => {
      release();
      await held;
    });
    expect(await log().findByRole("listitem", { name: "Settled R-22" })).toBeTruthy();
    expect(log().queryByText(/Request R-22 closed/)).toBeNull();
    expect(log().queryByText(/Read it: pulse-factory show R-22/)).toBeNull();
    expect(fake.requestsArgs).toEqual([{ all: true }]);
  });

  it("asks once when the read fails, shows no error, and does not ask again (C7)", async () => {
    const fake = seeded({ sessions: [alpha()] });
    fake.seedRequests([settledBy("R-22", "S-1", {}, "resume")]);
    fake.fail("requests", "server", "fake server", 1);
    await bootChat(fake, "S-1", settledChat());
    await requests(fake);
    await push(fake, itemFrame(6, { kind: "notice", code: "info", text: "Background task started." }), frames.delta("S-1", "Looking"));
    expect(fake.count("requests")).toBe(1);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByText(/fake server/)).toBeNull();
    // The chat keeps the lines it has: R-22's closed line, and no settled row.
    expect(log().getByText(/Request R-22 closed: answered\./)).toBeTruthy();
    expect(log().queryByRole("listitem", { name: "Settled R-22" })).toBeNull();
  });

  it("does not ask again for a request the read's answer leaves out (C7)", async () => {
    const fake = seeded({ sessions: [alpha()] });
    // The server no longer holds R-22: the read answers without it.
    await bootChat(fake, "S-1", settledChat());
    await requests(fake);
    expect(fake.count("requests")).toBe(1);
    // A later wake block lists R-22 again, and frames re-render the chat.
    const again = wakeText([{ request: "R-22", summary: "The seat of unit w1 is gone." }]);
    await push(fake, wake(6, again), itemFrame(7, done()), frames.delta("S-1", "Looking"));
    expect(fake.count("requests")).toBe(1);
    expect(log().getAllByRole("article", { name: "Notice from the controller" })).toHaveLength(2);
  });

  it("keeps the line of a notice of a request that no wake block lists", async () => {
    const text = wakeText([{ request: "R-22", summary: "The seat of unit w1 is gone." }]);
    await bootChat(seeded({ sessions: [alpha()] }), "S-1", [
      wake(1, text),
      itemFrame(2, done()),
      notice(3, "request_opened", "R-23", "Unit w1 stopped at stage implement and wrote a stop file."),
    ]);
    const lines = log().getAllByRole("article", { name: "Notice" });
    expect(lines).toHaveLength(1);
    expect(lines[0]?.textContent).toContain("pulse-factory show R-23");
  });

  it("keeps every notice line in a chat with no wake block", async () => {
    await bootChat(seeded({ sessions: [alpha()] }), "S-1", [
      notice(1, "request_opened", "R-22", "The seat of unit w1 is gone."),
      notice(2, "request_closed", "R-22", "Request R-22 closed: answered."),
    ]);
    expect(log().getAllByRole("article", { name: "Notice" })).toHaveLength(2);
  });
});
