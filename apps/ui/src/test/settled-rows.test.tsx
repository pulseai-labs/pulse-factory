// AC-6 (r2.s3.w5; frames 13a, 13c): Done today and the settled row. A request the Orchestrator settled reads
// "Settled by the Orchestrator", with the act in plain words, its reason and its time, apart from the rows the
// operator answered. It offers no act, and Details opens the facts of its record with no call.
import type { RequestSummary } from "@pulse-factory/api-client";
import { act, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { actWords, plainWords } from "../needs-you/actWords";
import { SettledRow } from "../needs-you/SettledRow";
import { boot, push, seeded } from "./chat-helpers";
import { cardEnv, decisionBlock, detailOf } from "./decision-fixtures";
import { ADDRESS, device, frames, project, requestFrames, requestSummary } from "./fake-transport";

const NOW = Date.now();
const iso = (minutesAgo: number) => new Date(NOW - minutesAgo * 60_000).toISOString();

function settledRow(id: string, settled: Partial<NonNullable<RequestSummary["settled"]>>, patch: Partial<RequestSummary> = {}): RequestSummary {
  return requestSummary(id, {
    kind: "stall",
    unit: "W-3",
    stage: "build",
    status: "answered",
    answered_at: iso(10),
    verbs: [],
    line: "below",
    summary: "W-3 stalled at build in S-1 skeleton spine.",
    settled: { act: "clear", reason: "A stall like this is usually transient.", session: "S-2", project: "P-1", generation: 1, agent: "orchestrator", ...settled },
    ...patch,
  });
}

function draw(request: RequestSummary, cause = "stall") {
  const env = cardEnv();
  const decision = decisionBlock({ cause, takes_text: false, options: [], refs: { project: "P-1", run: "R-1", unit: "W-3", stage: "build" } });
  const detail = detailOf(request, decision);
  render(<SettledRow request={request} body={detail} detail={detail} spine="S-1 skeleton spine" projects={env.projects} />);
  return within(screen.getByRole("listitem", { name: `Settled ${request.id}` }));
}

describe("the act in plain words (13c's table)", () => {
  const settled = (act: string, extra: Partial<NonNullable<RequestSummary["settled"]>> = {}) =>
    settledRow("R-1", { act, ...extra }).settled!;
  const text = (act: string, cause: string | undefined, extra: Partial<NonNullable<RequestSummary["settled"]>> = {}) =>
    plainWords(actWords(settled(act, extra), cause));

  it("clear: Started the seat again", () => {
    expect(text("clear", "stall")).toBe("Started the seat again");
  });

  it("resume on seat_lost: Started a lost seat fresh", () => {
    expect(text("resume", "seat_lost")).toBe("Started a lost seat fresh");
  });

  it("resume on host_unreachable: Re-attached to its seat when the result is attached", () => {
    expect(text("resume", "host_unreachable", { result: "attached" })).toBe("Re-attached to its seat");
  });

  it("resume on host_unreachable: Started a lost seat fresh when the result is gone", () => {
    expect(text("resume", "host_unreachable", { result: "gone" })).toBe("Started a lost seat fresh");
  });

  it("resume on host_unreachable: Re-attaching to its seat while the result is not stored (call 10)", () => {
    expect(text("resume", "host_unreachable")).toBe("Re-attaching to its seat");
  });

  it("resume on host_unreachable: Could not re-attach to its seat when the result is failed or unknown (call 10)", () => {
    expect(text("resume", "host_unreachable", { result: "failed" })).toBe("Could not re-attach to its seat");
    expect(text("resume", "host_unreachable", { result: "unknown" })).toBe("Could not re-attach to its seat");
  });

  it("rerun_check: Ran the checks again, and Could not run the checks again for failed or unknown (call 10)", () => {
    expect(text("rerun_check", "red_checks")).toBe("Ran the checks again");
    expect(text("rerun_check", "red_checks", { result: "ran" })).toBe("Ran the checks again");
    expect(text("rerun_check", "red_checks", { result: "failed" })).toBe("Could not run the checks again");
    expect(text("rerun_check", "red_checks", { result: "unknown" })).toBe("Could not run the checks again");
  });

  it("redispatch: Sent back to <stage>, with the stage in a chip", () => {
    const words = actWords(settled("redispatch", { to_stage: "fix" }), "red_checks");
    expect(words.chip).toBe("fix");
    expect(plainWords(words)).toBe("Sent back to fix");
  });

  it("resolve_conflict: Sent a seat to the conflict", () => {
    expect(text("resolve_conflict", "merge_conflict")).toBe("Sent a seat to the conflict");
  });

  it("an act the table lacks shows its code name, never nothing", () => {
    expect(text("close_stale", "stall")).toBe("close_stale");
  });
});

describe("a settled row", () => {
  it("reads the head, the kind, the place, the ID, the summary, the act, the reason, the side and the time", () => {
    const row = draw(settledRow("R-10", {}, { answered_at: "2026-11-28T15:22:00.000Z" }));
    expect(row.getByText("Settled by the Orchestrator")).toBeTruthy();
    expect(row.getByTestId("kind-label").textContent).toBe("STALLED");
    expect(row.getByText("S-1 skeleton spine · pulse-factory")).toBeTruthy();
    expect(row.getByText("R-10")).toBeTruthy();
    expect(row.getByText("W-3 stalled at build in S-1 skeleton spine.")).toBeTruthy();
    expect(row.getByText("Started the seat again")).toBeTruthy();
    expect(row.getByText("The Orchestrator’s reason")).toBeTruthy();
    expect(row.getByText("A stall like this is usually transient.")).toBeTruthy();
    expect(row.getByText("Below the line")).toBeTruthy();
    expect(row.getByText(/^\d\d:\d\d$/)).toBeTruthy();
  });

  it("has the violet look that tells it from an operator's row, and offers no act", () => {
    const row = draw(settledRow("R-10", {}));
    expect(screen.getByRole("listitem", { name: "Settled R-10" }).className).toContain("grant-settled");
    // Details is the only button: no Resume, Send, Approve or option.
    expect(row.getAllByRole("button").map((b) => b.textContent)).toEqual(["Details"]);
  });

  it("puts the stage of a redispatch in a code chip", () => {
    const row = draw(settledRow("R-28", { act: "redispatch", to_stage: "fix" }, { kind: "merge_failed" }), "red_checks");
    const chip = row.getByText("fix");
    expect(chip.tagName).toBe("CODE");
    expect(row.getByText(/Sent back to/)).toBeTruthy();
  });

  it("shows the reason as plain text: markup stays text and a control character is gone", () => {
    const reason = "<b>bold</b> <img src=x onerror=alert(1)>\u0007 done";
    const row = draw(settledRow("R-10", { reason }));
    const shown = row.getByText(/bold/);
    expect(shown.querySelector("b")).toBeNull();
    expect(shown.querySelector("img")).toBeNull();
    expect(shown.textContent).toContain("<b>bold</b>");
    expect(shown.textContent).not.toContain("\u0007");
  });

  it("uses the side the settle recorded", () => {
    const row = draw(settledRow("R-10", {}, { line: "below" }));
    expect(row.getByText("Below the line")).toBeTruthy();
  });

  it("opens Details in the row with the facts of its record, and makes no call", () => {
    const row = draw(settledRow("R-10", { act: "resume", session: "S-2", project: "P-1", generation: 3, result: "attached" }), "host_unreachable");
    expect(row.queryByText("Session")).toBeNull();
    act(() => row.getByRole("button", { name: "Details" }).click());
    const text = screen.getByRole("listitem", { name: "Settled R-10" }).textContent ?? "";
    expect(text).toContain("resume");
    expect(text).toContain("S-2");
    expect(text).toContain("P-1 · generation 3");
    expect(text).toContain("host_unreachable");
    expect(text).toContain("build");
  });
});

describe("Done today on the page", () => {
  const SERVER = { id: "0".repeat(64), name: "draco-desk" };

  async function openPage(rows: RequestSummary[]) {
    const fake = seeded({ projects: [project(1, "pulse-factory")], sessions: [] });
    fake.server = { address: ADDRESS, device: device("D-1", "MacBook"), server: SERVER };
    fake.seedRequests(rows);
    const user = await boot(fake);
    await push(fake, frames.hello(fake.sessions));
    await act(async () => {
      fake.requestFrame(requestFrames.requests(rows, null));
    });
    await user.click(screen.getByRole("button", { name: "Needs you" }));
    await screen.findByRole("heading", { name: "Done today" });
    return { fake, user };
  }

  it("names the section and the list Done today, and no longer Answered today", async () => {
    await openPage([]);
    expect(screen.getByRole("heading", { name: "Done today" })).toBeTruthy();
    expect(screen.queryByText("Answered today")).toBeNull();
    expect(screen.getByText("Nothing answered in the last day.")).toBeTruthy();
  });

  it("draws a settled request as the settled row and an answered one as the operator's row, newest first", async () => {
    const answered = requestSummary("R-11", { kind: "stop", status: "answered", answered_at: iso(30), verbs: [], reason: "Should coupon codes be case-sensitive?" });
    const settled = settledRow("R-10", {}, { answered_at: iso(5) });
    await openPage([answered, settled]);
    const list = screen.getByRole("list", { name: "Done today" });
    const items = within(list).getAllByRole("listitem");
    expect(items.map((i) => i.getAttribute("aria-label"))).toEqual(["Settled R-10", "Answered R-11"]);
    expect(within(items[0]!).getByText("Settled by the Orchestrator")).toBeTruthy();
    expect(within(items[1]!).queryByText("Settled by the Orchestrator")).toBeNull();
    expect(screen.getByTestId("answered-count").textContent).toBe("2");
  });
});
