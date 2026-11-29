// AC-6 (r2.s3.w5; frames 13a, 13b): the line row of a Needs you card. A card says which side of the line its
// request is on; a card below the line says that the Orchestrator was told, and when, or offers the grant. Every
// button of the card stays on every state (brief section 1).
import type { ClearGrant, RequestSummary } from "@pulse-factory/api-client";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { clock } from "../components/format";
import { RequestCard, type CardEnv, type CardGrant } from "../needs-you/cards";
import { boot, push, seeded } from "./chat-helpers";
import { answerOption, cardEnv, decisionBlock, detailOf, resumeOption } from "./decision-fixtures";
import { ADDRESS, clearGrant, device, frames, mergeAck, project, requestFrames, requestSummary, runSummary } from "./fake-transport";

const WOKEN = "2026-11-28T15:10:00.000Z";

function grantEnv(patch: Partial<CardGrant> = {}): CardGrant {
  return { grants: {}, os: "linux", runs: null, lines: {}, onAskGive: vi.fn(), onRetry: vi.fn(), ...patch };
}

function stall(patch: Partial<RequestSummary> = {}): RequestSummary {
  return requestSummary("R-12", { kind: "stall", unit: "W-1", stage: "build", line: "below", ...patch });
}

function draw(request: RequestSummary, env: Partial<CardEnv> = {}, decision = decisionBlock({ cause: "stall", takes_text: false, options: [resumeOption("resume", "Resume")] })) {
  const full = cardEnv({ detail: detailOf(request, decision), ...env });
  render(<RequestCard request={request} env={full} />);
  return { card: within(screen.getByRole("article", { name: `Request ${request.id}` })), env: full };
}

const live = (project_id = "P-1"): Record<string, ClearGrant> => ({ [project_id]: clearGrant(project_id) });

describe("the line row of a card", () => {
  it("says Above the line, and that only the operator can settle it", () => {
    const { card } = draw(stall({ line: "above" }), { grant: grantEnv() });
    const row = within(card.getByTestId("line-row"));
    expect(row.getByText("Above the line")).toBeTruthy();
    expect(row.getByText("Only you can settle this. It waits for you.")).toBeTruthy();
    expect(card.getByTestId("line-row").getAttribute("data-line")).toBe("above");
  });

  it("says that the Orchestrator was told, and when, below the line with a live grant", () => {
    const { card } = draw(stall({ woken_at: WOKEN }), { grant: grantEnv({ grants: live() }) });
    const row = within(card.getByTestId("line-row"));
    expect(row.getByText("Below the line")).toBeTruthy();
    const at = clock(Date.parse(WOKEN));
    expect(card.getByTestId("line-row").textContent).toContain(
      `The Orchestrator was told at ${at} and may settle it under pulse-factory’s grant. You can still act.`,
    );
  });

  it("says that the Orchestrator may settle it, with no `was told`, when it was not woken yet", () => {
    const { card } = draw(stall(), { grant: grantEnv({ grants: live() }) });
    const text = card.getByTestId("line-row").textContent ?? "";
    expect(text).toContain("The Orchestrator may settle it under pulse-factory’s grant. You can still act.");
    expect(text).not.toContain("was told");
  });

  it("offers the grant below the line with no grant, and the button asks to give it in place", () => {
    const onAskGive = vi.fn();
    const { card } = draw(stall(), { grant: grantEnv({ onAskGive }) });
    expect(card.getByTestId("line-row").textContent).toContain(
      "The Orchestrator could settle this, but pulse-factory has no grant. It waits for you.",
    );
    fireEvent.click(card.getByRole("button", { name: "Give pulse-factory the grant…" }));
    expect(onAskGive).toHaveBeenCalledWith({ id: "P-1", name: "pulse-factory" });
  });

  it("shows the working state of a press from the card, and its refusal with Try again", () => {
    const onRetry = vi.fn();
    const working = draw(stall(), { grant: grantEnv({ lines: { "P-1": { phase: "spending", verb: "grant_clear", message: null, again: false } } }) });
    expect((working.card.getByRole("button", { name: "Giving…" }) as HTMLButtonElement).disabled).toBe(true);
    expect(working.card.queryByRole("button", { name: "Give pulse-factory the grant…" })).toBeNull();
    document.body.innerHTML = "";
    const refused = draw(stall(), {
      grant: grantEnv({ onRetry, lines: { "P-1": { phase: "ended", verb: "grant_clear", message: "Not today.", again: true } } }),
    });
    expect(refused.card.getByText("draco-desk refused it.")).toBeTruthy();
    fireEvent.click(refused.card.getByRole("button", { name: "Try again" }));
    expect(onRetry).toHaveBeenCalledWith("P-1");
  });

  it("says a run has no project when the block names none and the run list knows none", () => {
    const decision = decisionBlock({ cause: "stall", takes_text: false, options: [], refs: { run: "R-1", unit: "W-1", stage: "build" } });
    const { card } = draw(stall(), { grant: grantEnv() }, decision);
    expect(card.getByTestId("line-row").textContent).toContain(
      "The Orchestrator could settle this, but run R-1 has no project. It waits for you.",
    );
    expect(card.queryByRole("button", { name: /the grant…/ })).toBeNull();
  });

  it("takes the project of a run from the run list when the card has no block", () => {
    const request = stall({ unit: "W-1" });
    const runs = { schema_version: 1, runs: [runSummary("R-1", { project_id: "P-1" })] };
    render(<RequestCard request={request} env={cardEnv({ detail: detailOf(request, undefined, {}), grant: grantEnv({ runs, grants: live() }) })} />);
    expect(screen.getByTestId("line-row").textContent).toContain("may settle it under pulse-factory’s grant");
  });

  it("says the run is halted, and that the Orchestrator takes no act on it", () => {
    const runs = { schema_version: 1, runs: [runSummary("R-1", { halted_reason: "stop file", project_id: "P-1" })] };
    const { card } = draw(stall(), { grant: grantEnv({ runs, grants: live() }) });
    expect(card.getByTestId("line-row").textContent).toContain(
      "The run is halted, so the Orchestrator takes no act on it. It waits for you.",
    );
  });

  it("says the server settles nothing yet when its OS is not linux", () => {
    const { card } = draw(stall(), { grant: grantEnv({ os: "macos", grants: live() }) });
    expect(card.getByTestId("line-row").textContent).toContain(
      "The Orchestrator settles nothing on this server yet. It waits for you.",
    );
  });

  it("draws no row for a summary with no `line`, as an older server sends it", () => {
    const request = requestSummary("R-12", { kind: "stall", unit: "W-1", stage: "build" });
    const { card } = draw(request, { grant: grantEnv() });
    expect(card.queryByTestId("line-row")).toBeNull();
  });

  it("draws the row on the merge card, a block card and a card with no block", () => {
    const merge = mergeAck("R-3", { line: "above" });
    const m = draw(merge, {}, decisionBlock({ cause: "merge_waits_ack", options: [{ id: "approve", label: "Approve merge", detail: "Merges the PR.", effect: { verb: "ack" }, by: "controller" }] }));
    expect(m.card.getByText("Only you can settle this. It waits for you.")).toBeTruthy();
    document.body.innerHTML = "";
    const plain = requestSummary("R-4", { kind: "stop", unit: "u1", line: "above" });
    render(<RequestCard request={plain} env={cardEnv({ detail: detailOf(plain, undefined, { stop_text: "Which?" }) })} />);
    expect(screen.getByTestId("line-row").textContent).toContain("Only you can settle this. It waits for you.");
    document.body.innerHTML = "";
    const oldMerge = mergeAck("R-5", { line: "above" });
    render(<RequestCard request={oldMerge} env={cardEnv({ detail: detailOf(oldMerge, undefined, {}) })} />);
    expect(screen.getByTestId("line-row").textContent).toContain("Only you can settle this. It waits for you.");
  });

  // Gap 8 of the r2.s3 gap walk (13b): on the merge approval card the row sits in the facts block, under the ID chips and
  // before the branches and Approve the merge, not at the card's bottom.
  it("puts the row of a merge card in its facts block, before the branches", () => {
    const merge = mergeAck("R-3", { line: "above" });
    const { card } = draw(merge, {}, decisionBlock({ cause: "merge_waits_ack", options: [{ id: "approve", label: "Approve merge", detail: "Merges the PR.", effect: { verb: "ack" }, by: "controller" }] }));
    const row = card.getByTestId("line-row");
    const from = card.getByTestId("merge-from");
    const approve = card.getByRole("button", { name: "Approve merge" });
    expect(row.compareDocumentPosition(from) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(row.compareDocumentPosition(approve) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(row.previousElementSibling?.textContent).toContain("project");
    document.body.innerHTML = "";
    const oldMerge = mergeAck("R-5", { line: "above" });
    render(<RequestCard request={oldMerge} env={cardEnv({ detail: detailOf(oldMerge, undefined, {}) })} />);
    const oldRow = screen.getByTestId("line-row");
    expect(oldRow.compareDocumentPosition(screen.getByTestId("merge-from")) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("leaves every button of a card below the line enabled and pressing, with a live grant", () => {
    const onAct = vi.fn();
    const decision = decisionBlock({
      cause: "stop_file",
      takes_text: true,
      options: [answerOption("s1", "Use SQLite"), resumeOption("resume", "Resume", "implement")],
    });
    const request = requestSummary("R-12", { kind: "stop", unit: "u1", line: "below", woken_at: WOKEN });
    const { card } = draw(request, { grant: grantEnv({ grants: live() }), onAct }, decision);
    const sqlite = card.getByRole("button", { name: /Use SQLite/ }) as HTMLButtonElement;
    const resume = card.getByRole("button", { name: /Resume/ }) as HTMLButtonElement;
    expect(sqlite.disabled).toBe(false);
    expect(resume.disabled).toBe(false);
    fireEvent.click(sqlite);
    fireEvent.click(resume);
    expect(onAct).toHaveBeenCalledTimes(2);
    // Send stays too: a typed answer.
    fireEvent.change(card.getByRole("textbox"), { target: { value: "go" } });
    const send = card.getByRole("button", { name: "Send" }) as HTMLButtonElement;
    expect(send.disabled).toBe(false);
    fireEvent.click(send);
    expect(onAct).toHaveBeenLastCalledWith({ kind: "send", text: "go", unit: "u1" });
  });

  it("keeps Approve merge on a merge card below the line", () => {
    const onAct = vi.fn();
    const merge = mergeAck("R-3", { line: "below" });
    const decision = decisionBlock({ cause: "merge_waits_ack", options: [{ id: "approve", label: "Approve merge", detail: "Merges the PR.", effect: { verb: "ack" }, by: "controller" }] });
    const { card } = draw(merge, { grant: grantEnv({ grants: live() }), onAct }, decision);
    const approve = card.getByRole("button", { name: "Approve merge" }) as HTMLButtonElement;
    expect(approve.disabled).toBe(false);
    fireEvent.click(approve);
    expect(onAct).toHaveBeenCalledTimes(1);
  });

  it("draws the compact row in the dock: the same words, with the Orchestrator's avatar after was told", () => {
    const { card } = draw(stall({ woken_at: WOKEN }), { compact: true, grant: grantEnv({ grants: live() }) });
    const row = card.getByTestId("line-row");
    expect(row.className).toContain("grant-linerow-compact");
    expect(row.textContent).toContain("The Orchestrator was told at");
    expect(row.querySelector("[data-agent=orchestrator]")).not.toBeNull();
  });
});

describe("the line row in the app: Give in place", () => {
  const SERVER = { id: "0".repeat(64), name: "draco-desk" };

  async function openNeedsYou() {
    const fake = seeded({ projects: [project(1, "alpha")], sessions: [] });
    fake.server = { address: ADDRESS, device: device("D-1", "MacBook"), server: SERVER };
    const row = requestSummary("R-12", { kind: "stall", unit: "W-1", stage: "build", line: "below" });
    fake.seedRequests([row]);
    fake.decisions["R-12"] = decisionBlock({ cause: "stall", takes_text: false, options: [resumeOption("resume", "Resume")], refs: { project: "P-1", run: "R-1", unit: "W-1", stage: "build" } });
    const user = await boot(fake);
    await push(fake, frames.hello(fake.sessions));
    await act(async () => {
      fake.requestFrame(requestFrames.requests([row], null, []));
    });
    await user.click(screen.getByRole("button", { name: "Needs you" }));
    return { fake, user };
  }

  it("opens the dialog on the card, gives the grant in two calls, and the row reads that the grant is live", async () => {
    const { fake, user } = await openNeedsYou();
    const card = within(await screen.findByRole("article", { name: "Request R-12" }));
    await user.click(await card.findByRole("button", { name: "Give alpha the grant…" }));
    const dialog = within(await screen.findByRole("dialog", { name: "Give the Orchestrator the grant for alpha?" }));
    expect(fake.count("confirmCode")).toBe(0);
    await user.click(dialog.getByRole("button", { name: "Give the grant" }));
    await waitFor(() => expect(fake.count("grantClear")).toBe(1));
    expect(fake.confirmArgs[0]!.subject).toEqual({ kind: "grant", project_id: "P-1", verb: "grant_clear" });
    await waitFor(() => expect(card.getByTestId("line-row").textContent).toContain("may settle it under alpha’s grant"));
    expect(card.queryByRole("button", { name: /the grant…/ })).toBeNull();
  });
});
