// AC-7 (r2.s3.w5; frame 13e): the grant on the start card. A card whose project holds no live grant offers the
// toggle "Also give the Orchestrator the grant for <project>", off by default; with it on, the one press on Start
// workflow arms the run and then gives the grant. A failed grant press leaves the run started and offers Try again
// for the grant alone. A card whose project holds a live grant shows no toggle.
import type { ChatItemBody } from "@pulse-factory/api-client";
import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { clock } from "../components/format";
import { alpha, bootChat, main, push, seeded } from "./chat-helpers";
import { clearGrant, frames, item, requestFrames, type FakeTransport } from "./fake-transport";

const PLAN = "a".repeat(64);
const CARD: ChatItemBody = {
  kind: "start_card",
  proposal: "sp-1",
  project_id: "P-1",
  project_name: "alpha",
  plan_sha256: PLAN,
  summary: {
    schema_version: 1,
    spine: "s1",
    items: 3,
    workflow: { name: "ossify-spine", version: 2 },
    roles: [{ name: "implementer", runtime: "claude-code", model: "fake-model" }],
    caps: { model_sessions: 12, cold_builds: 2, seeds: [], relaunch: "once", loops: [] },
    plugins: [],
    most_launches: 9,
    merges: [{ track: "item", base: "spine/s1", sentence: "item PRs merge into spine/s1 on green checks with no ack" }],
    base_pushes: [],
    replaces: null,
    paper: null,
    forge_repo: "pulseai-labs/alpha",
    default_branch: "main",
  },
  params: { goal: "demo" },
  ledger: "docs/ledger.md",
  plugin_roots: [],
};
const cardFrame = () => frames.item(item("S-1", 1, CARD));
const armed = () =>
  frames.item(
    item("S-1", 2, { kind: "start_result", outcome: "answered", result: "armed", reason: null, run: "run-1", device: "D-1" }, { answers_seq: 1, created_at: "2026-11-28T10:00:00Z" }),
  );

const startCard = () => within(screen.getByTestId("start-card"));
const toggle = () => startCard().queryByRole("checkbox", { name: "Also give the Orchestrator the grant for alpha" });
const press = () => startCard().getByTestId("start-workflow");

/** A booted chat with the card and the requests state told (the grants with it). */
async function open(fake: FakeTransport, grants = [] as ReturnType<typeof clearGrant>[]) {
  const user = await bootChat(fake, "S-1", [cardFrame()]);
  await act(async () => {
    fake.requestFrame(requestFrames.requests([], null, grants));
  });
  return user;
}

describe("the toggle on a start card (13e)", () => {
  it("is off by default, with 13e's text, and reads no setting while it is off", async () => {
    const fake = seeded();
    await open(fake);
    const box = toggle();
    expect(box).not.toBeNull();
    expect(box?.getAttribute("aria-checked")).toBe("false");
    expect(startCard().getByText(/It may then settle this run’s halts below the line, inside its launch count\./)).toBeTruthy();
    expect(startCard().getByText(/Start workflow gives it with the same press\./)).toBeTruthy();
    expect(fake.count("settingsGet")).toBe(0);
    expect(startCard().queryByText("Turns it can start on its own")).toBeNull();
  });

  it("reads the settings when it is turned on and shows the bound", async () => {
    const fake = seeded();
    const user = await open(fake);
    await user.click(toggle()!);
    expect(toggle()?.getAttribute("aria-checked")).toBe("true");
    expect(await startCard().findByText(/At most 4 such turns until your next message in that chat/)).toBeTruthy();
    expect(fake.count("settingsGet")).toBe(1);
    expect(fake.settingsGetArgs[0]).toEqual({ project_id: "P-1", agent_id: "orchestrator" });
  });

  // Gap 1 of the r2.s3 gap walk (13e): the bound is plain grey text inside the toggle's sentence, with no inset box, no
  // "Turns it can start on its own" label and no "Reading the settings." while the read runs.
  it("draws the bound as part of the toggle's grey text, with no box, no label and no reading line", async () => {
    const fake = seeded();
    let release = () => {};
    fake.settingsGate = new Promise<void>((r) => {
      release = r;
    });
    const user = await open(fake);
    await user.click(toggle()!);
    expect(startCard().queryByText("Reading the settings.")).toBeNull();
    expect(startCard().queryByTestId("grant-bound")).toBeNull();
    expect(startCard().getByText(/It may then settle this run’s halts below the line, inside its launch count\. Start workflow gives it with the same press\./)).toBeTruthy();
    await act(async () => {
      release();
    });
    const bound = await startCard().findByTestId("grant-bound-sentences");
    const text = bound.closest(".start-grant-text");
    expect(text).not.toBeNull();
    expect(text?.textContent).toBe(
      "It may then settle this run’s halts below the line, inside its launch count. A halt below the line can start a turn of the Orchestrator with no one present, and each turn spends tokens. At most 4 such turns until your next message in that chat, and at most 6 an hour. So at most 4 while you are away, and at most 144 a day if you keep writing. Start workflow gives it with the same press.",
    );
    expect(startCard().queryByText("Turns it can start on its own")).toBeNull();
    expect(startCard().queryByTestId("grant-bound")).toBeNull();
  });

  it("a failed read shows its line under the text, with Retry now and no numbers", async () => {
    const fake = seeded();
    fake.fail("settingsGet", "server", "the store is down", 1);
    const user = await open(fake);
    await user.click(toggle()!);
    expect(await startCard().findByText("The bound could not be read from the settings.")).toBeTruthy();
    expect(startCard().queryByTestId("grant-bound-sentences")).toBeNull();
    await user.click(startCard().getByRole("button", { name: "Retry now" }));
    expect(await startCard().findByTestId("grant-bound-sentences")).toBeTruthy();
    expect(fake.count("settingsGet")).toBe(2);
  });

  it("is absent when the project holds a live grant", async () => {
    const fake = seeded();
    await open(fake, [clearGrant("P-1")]);
    expect(toggle()).toBeNull();
    expect(startCard().queryByText(/Start workflow gives it with the same press\./)).toBeNull();
    expect(press()).toBeTruthy();
  });

  it("is absent until the server has told the grants", async () => {
    const fake = seeded();
    await bootChat(fake, "S-1", [cardFrame()]);
    expect(toggle()).toBeNull();
  });
});

describe("the press with the toggle (13e)", () => {
  it("off: two calls, the code and the arm, and no grant", async () => {
    const fake = seeded();
    const user = await open(fake);
    await user.click(press());
    await waitFor(() => expect(fake.count("arm")).toBe(1));
    expect(fake.calls.filter((c) => c === "confirmCode" || c === "arm" || c === "grantClear")).toEqual(["confirmCode", "arm"]);
    expect(fake.count("grantClear")).toBe(0);
  });

  it("on: four calls in order, the code and the arm, then the code and the grant for the card's project", async () => {
    const fake = seeded();
    const user = await open(fake);
    await user.click(toggle()!);
    await user.click(press());
    await waitFor(() => expect(fake.count("grantClear")).toBe(1));
    expect(fake.calls.filter((c) => c === "confirmCode" || c === "arm" || c === "grantClear")).toEqual(["confirmCode", "arm", "confirmCode", "grantClear"]);
    expect(fake.confirmArgs[0]!.subject.kind).toBe("arm");
    expect(fake.confirmArgs[1]!.subject).toEqual({ kind: "grant", project_id: "P-1", verb: "grant_clear" });
    expect(fake.grantArgs[0]!.args.project_id).toBe("P-1");
    // The grant takes its own code and its own command ID.
    expect(fake.grantArgs[0]!.args.command_id).not.toBe(fake.armArgs[0]!.command_id);
  });

  it("on: the Started block shows 'Grant given <device> · <time> · <project>' and no toggle", async () => {
    const fake = seeded();
    const user = await open(fake);
    await user.click(toggle()!);
    await user.click(press());
    await waitFor(() => expect(fake.count("grantClear")).toBe(1));
    await push(fake, armed());
    const line = await startCard().findByTestId("start-grant-given");
    expect(line.textContent).toContain("Grant given");
    expect(line.textContent).toContain(`MacBook · ${clock(Date.parse("2026-11-28T10:00:00.000Z"))}`);
    expect(line.textContent).toContain("· alpha");
    expect(toggle()).toBeNull();
    expect(startCard().getByTestId("start-outcome").textContent).toContain("Started");
  });

  it("a grant press that fails leaves the run started, shows its state line, and Try again presses the grant alone", async () => {
    const fake = seeded();
    fake.fail("grantClear", "refused", "the code was already used", 1, "code_used");
    const user = await open(fake);
    await user.click(toggle()!);
    await user.click(press());
    const state = await startCard().findByRole("alert");
    expect(state.textContent).toContain(" refused it. ");
    expect(fake.count("arm")).toBe(1);
    await push(fake, armed());
    expect(startCard().getByTestId("start-outcome").textContent).toContain("Started");
    await user.click(within(state).getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(fake.count("grantClear")).toBe(2));
    expect(fake.count("arm")).toBe(1);
    expect(fake.count("confirmCode")).toBe(3);
    expect(await startCard().findByText("Grant given")).toBeTruthy();
  });

  it("a refused arm gives no grant", async () => {
    const fake = seeded();
    fake.fail("arm", "refused", "the code was already used", 1);
    const user = await open(fake);
    await user.click(toggle()!);
    await user.click(press());
    expect((await startCard().findByRole("alert")).textContent).toBe("the code was already used");
    expect(fake.count("grantClear")).toBe(0);
    expect(fake.count("confirmCode")).toBe(1);
  });

  it("names the project by its own name, from the card", async () => {
    const fake = seeded({ sessions: [alpha()] });
    await open(fake);
    expect(main().getByText("Also give the Orchestrator the grant for alpha")).toBeTruthy();
  });
});
