// AC-5 (r2.s3.w5; frames 13d, 13h, 13i): the grant line on Projects, its open block, the Give dialog and the
// press behind Give and End. The fake transport stands in for the server.
import type { ClearGrant } from "@pulse-factory/api-client";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { clock } from "../components/format";
import { boot, push, seeded, type User } from "./chat-helpers";
import { ADDRESS, FakeTransport, clearGrant, device, frames, project, requestFrames } from "./fake-transport";

const SERVER = { id: "0".repeat(64), name: "draco-desk" };

/** alpha (P-1) and beta (P-2), on a server named draco-desk. */
function rig(): FakeTransport {
  const fake = seeded({ projects: [project(1, "alpha"), project(2, "beta")], sessions: [] });
  fake.server = { address: ADDRESS, device: device("D-1", "MacBook"), server: SERVER };
  fake.statusServer = SERVER;
  return fake;
}

const block = (name: string) => within(screen.getByRole("group", { name }));

async function grantsFrame(fake: FakeTransport, grants: ClearGrant[]) {
  await act(async () => {
    fake.requestFrame(requestFrames.grants(grants));
  });
}

async function boot13(fake: FakeTransport, grants: ClearGrant[] = []): Promise<User> {
  const user = await boot(fake);
  await push(fake, frames.hello(fake.sessions));
  await act(async () => {
    fake.requestFrame(requestFrames.requests([], null, grants));
  });
  await screen.findByRole("group", { name: "alpha" });
  return user;
}

/** Holds the next call of `method` until `release` runs. */
function hold(fake: FakeTransport, method: "grantClear" | "grantRevoke" | "confirmCode"): () => void {
  let release = () => {};
  const gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const original = fake[method].bind(fake) as (a: never) => Promise<unknown>;
  (fake as unknown as Record<string, unknown>)[method] = async (args: never) => {
    await gate;
    return original(args);
  };
  return release;
}

describe("the grant line (13d, 13h)", () => {
  it("reads Off with Give the grant when the project holds no grant, and makes no call to say so", async () => {
    const fake = rig();
    await boot13(fake);
    const a = block("alpha");
    expect(a.getByText("Orchestrator grant")).toBeTruthy();
    expect(a.getByText("Off")).toBeTruthy();
    expect(a.getByRole("button", { name: "Give the grant" })).toBeTruthy();
    expect(a.queryByRole("button", { name: "End the grant" })).toBeNull();
    // The page makes no call at start beyond today's: no settings read, no confirm code.
    expect(fake.count("settingsGet")).toBe(0);
    expect(fake.count("confirmCode")).toBe(0);
  });

  it("reads On since <time> · given from the CLI, with End the grant, from a CLI grant", async () => {
    const fake = rig();
    await boot13(fake, [clearGrant("P-1", { granted_by: "cli", granted_at: "2026-11-28T09:15:00.000Z" })]);
    const a = block("alpha");
    const at = clock(Date.parse("2026-11-28T09:15:00.000Z"));
    expect(a.getByText(at)).toBeTruthy();
    const from = a.getByText("· given from the CLI");
    expect(from.className).toContain("grant-from");
    expect(a.getByRole("button", { name: "End the grant" })).toBeTruthy();
    expect(a.queryByRole("button", { name: "Give the grant" })).toBeNull();
    // The other project holds none.
    expect(block("beta").getByText("Off")).toBeTruthy();
  });

  it("names the device that gave it, parsed from the holder label", async () => {
    const fake = rig();
    await boot13(fake, [clearGrant("P-2", { granted_by: "device D-1 (MacBook)" })]);
    const b = block("beta");
    const from = b.getByText("· given from MacBook");
    expect(from.className).toContain("grant-from");
  });

  it("follows a grants frame with no call", async () => {
    const fake = rig();
    await boot13(fake);
    const before = [...fake.calls];
    await grantsFrame(fake, [clearGrant("P-1")]);
    expect(block("alpha").getByRole("button", { name: "End the grant" })).toBeTruthy();
    await grantsFrame(fake, []);
    expect(block("alpha").getByText("Off")).toBeTruthy();
    expect(fake.calls).toEqual(before);
  });

  it("opens What it allows at once, reads the three keys once for the project and the Orchestrator, and reads again at the next open", async () => {
    const fake = rig();
    const user = await boot13(fake);
    const a = block("alpha");
    const toggle = a.getByRole("button", { name: /What it allows/ });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    await user.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    await a.findByText(/The Orchestrator may settle halts below the line in this project/);
    expect(a.getByText("A halted run takes no act of the Orchestrator.", { exact: false })).toBeTruthy();
    expect(a.getByText("Giving or ending the grant asks this Mac for a confirm code, as an answer does.", { exact: false })).toBeTruthy();
    expect(a.getByText("Turns it can start on its own")).toBeTruthy();
    // The fake's settings: wake below, 6 an hour, a cap of 4.
    expect(await a.findByText(/At most 4 such turns until your next message in that chat, and at most 6 an hour/)).toBeTruthy();
    expect(a.getByText("autopilot.wake below · autopilot.wakes_per_hour 6 · chat.self_turn_cap 4")).toBeTruthy();
    expect(fake.count("settingsGet")).toBe(1);
    expect(fake.settingsGetArgs[0]).toEqual({ project_id: "P-1", agent_id: "orchestrator" });
    await user.click(toggle);
    expect(a.queryByText(/The Orchestrator may settle halts below the line/)).toBeNull();
    expect(fake.count("settingsGet")).toBe(1);
    await user.click(toggle);
    await a.findByText(/At most 4 such turns/);
    expect(fake.count("settingsGet")).toBe(2);
  });

  it("shows one line with Retry now, and no numbers, when the settings cannot be read", async () => {
    const fake = rig();
    fake.fail("settingsGet", "server", "the settings table is unreadable", 1);
    const user = await boot13(fake);
    const a = block("alpha");
    await user.click(a.getByRole("button", { name: /What it allows/ }));
    const retry = await a.findByRole("button", { name: "Retry now" });
    expect(a.queryByText(/At most/)).toBeNull();
    expect(a.queryByText(/autopilot\.wakes_per_hour/)).toBeNull();
    await user.click(retry);
    expect(await a.findByText(/At most 4 such turns/)).toBeTruthy();
    expect(fake.count("settingsGet")).toBe(2);
  });

  it("says that the server settles nothing yet when its OS is not linux, and not when it is", async () => {
    const mac = rig();
    mac.os = "macos";
    const user = await boot13(mac);
    await user.click(block("alpha").getByRole("button", { name: /What it allows/ }));
    expect(
      await block("alpha").findByText("This server runs macOS. You can give the grant, but the Orchestrator settles nothing here yet."),
    ).toBeTruthy();
  });

  // Gap 11 of the r2.s3 gap walk (13h): the macOS line is a box with the ↻ icon, between the bound and the closing line.
  it("draws the OS line as a box with the refresh icon, between the bound and the closing line", async () => {
    const mac = rig();
    mac.os = "macos";
    const user = await boot13(mac);
    await user.click(block("alpha").getByRole("button", { name: /What it allows/ }));
    const text = await block("alpha").findByText(/^This server runs macOS\./);
    const box = text.closest('[data-testid="grant-open-os"]') as HTMLElement;
    expect(box).not.toBeNull();
    expect(box.classList.contains("grant-state-down")).toBe(true);
    expect(box.querySelector('[data-icon="refresh"]')).not.toBeNull();
    const bound = block("alpha").getByTestId("grant-bound");
    const closing = block("alpha").getByText(/^A halted run takes no act of the Orchestrator\./);
    expect(box.previousElementSibling).toBe(bound);
    expect(box.nextElementSibling).toBe(closing);
  });

  it("has no OS line on a linux server", async () => {
    const fake = rig();
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: /What it allows/ }));
    await block("alpha").findByText(/At most 4 such turns/);
    expect(block("alpha").queryByText(/This server runs/)).toBeNull();
  });
});

describe("the Give dialog (13i)", () => {
  async function openDialog(fake: FakeTransport) {
    const user = await boot13(fake);
    const give = block("alpha").getByRole("button", { name: "Give the grant" });
    await user.click(give);
    const dialog = within(await screen.findByRole("dialog", { name: "Give the Orchestrator the grant for alpha?" }));
    return { user, give, dialog };
  }

  it("opens a modal with the title, the allows text, the bound and two buttons, and no code field", async () => {
    const fake = rig();
    const { dialog } = await openDialog(fake);
    const el = screen.getByRole("dialog", { name: "Give the Orchestrator the grant for alpha?" });
    expect(el.getAttribute("aria-modal")).toBe("true");
    expect(dialog.getByText(/The Orchestrator may settle halts below the line in this project/)).toBeTruthy();
    expect(await dialog.findByText(/At most 4 such turns until your next message in that chat, and at most 6 an hour/)).toBeTruthy();
    // 13i draws no values line.
    expect(dialog.queryByText(/autopilot\.wake below/)).toBeNull();
    expect(dialog.getByRole("button", { name: "Give the grant" })).toBeTruthy();
    expect(dialog.getByRole("button", { name: "Cancel" })).toBeTruthy();
    expect(dialog.queryByRole("textbox")).toBeNull();
    // Opening it makes no confirm call and no grant call.
    expect(fake.count("confirmCode")).toBe(0);
    expect(fake.count("grantClear")).toBe(0);
  });

  it("closes on Cancel with no call, and gives focus back to the control that opened it", async () => {
    const fake = rig();
    const { user, give, dialog } = await openDialog(fake);
    await user.click(dialog.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(give);
    expect(fake.count("confirmCode")).toBe(0);
    expect(fake.count("grantClear")).toBe(0);
  });

  it("closes on Escape with no call, and gives focus back", async () => {
    const fake = rig();
    const { user, give } = await openDialog(fake);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(give);
    expect(fake.count("confirmCode")).toBe(0);
  });

  it("reads the settings at each open", async () => {
    const fake = rig();
    const { user, dialog } = await openDialog(fake);
    await dialog.findByText(/At most 4 such turns/);
    expect(fake.count("settingsGet")).toBe(1);
    await user.click(dialog.getByRole("button", { name: "Cancel" }));
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    await screen.findByRole("dialog");
    await waitFor(() => expect(fake.count("settingsGet")).toBe(2));
  });
});

describe("the press behind Give the grant and End the grant", () => {
  it("makes exactly two calls, confirmCode with the grant subject and grantClear with that code and another command ID", async () => {
    const fake = rig();
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    const dialog = within(await screen.findByRole("dialog"));
    const before = fake.calls.length;
    await user.click(dialog.getByRole("button", { name: "Give the grant" }));
    await waitFor(() => expect(fake.count("grantClear")).toBe(1));
    expect(fake.calls.slice(before)).toEqual(["confirmCode", "grantClear"]);
    expect(fake.confirmArgs).toHaveLength(1);
    const ask = fake.confirmArgs[0]!;
    expect(ask.subject).toEqual({ kind: "grant", project_id: "P-1", verb: "grant_clear" });
    const spend = fake.grantArgs[0]!;
    expect(spend.verb).toBe("grant_clear");
    expect(spend.args.project_id).toBe("P-1");
    expect(spend.args.code).toMatch(/^pfc1-/);
    expect(spend.args.command_id).not.toBe(ask.command_id);
    // The dialog closed, and the answer turned the line on at once.
    expect(screen.queryByRole("dialog")).toBeNull();
    const a = block("alpha");
    expect(await a.findByRole("button", { name: "End the grant" })).toBeTruthy();
    expect(a.getByText("· given from MacBook")).toBeTruthy();
  });

  it("shows Giving… and disables the control while the press is in flight", async () => {
    const fake = rig();
    const release = hold(fake, "grantClear");
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Give the grant" }));
    const working = await block("alpha").findByRole("button", { name: "Giving…" });
    expect((working as HTMLButtonElement).disabled).toBe(true);
    // A second press while the first is in flight starts nothing.
    fireEvent.click(working);
    fireEvent.click(working);
    expect(fake.count("confirmCode")).toBe(1);
    await act(async () => release());
    expect(await block("alpha").findByRole("button", { name: "End the grant" })).toBeTruthy();
    expect(fake.count("grantClear")).toBe(1);
  });

  it("ends the grant in one press with no dialog: two calls, Ending…, then Off", async () => {
    const fake = rig();
    fake.grantRows = [clearGrant("P-1")];
    const release = hold(fake, "grantRevoke");
    const user = await boot13(fake, [clearGrant("P-1")]);
    const before = fake.calls.length;
    await user.click(block("alpha").getByRole("button", { name: "End the grant" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    const working = await block("alpha").findByRole("button", { name: "Ending…" });
    expect((working as HTMLButtonElement).disabled).toBe(true);
    await act(async () => release());
    expect(await block("alpha").findByText("Off")).toBeTruthy();
    expect(fake.calls.slice(before)).toEqual(["confirmCode", "grantRevoke"]);
    expect(fake.confirmArgs[0]!.subject).toEqual({ kind: "grant", project_id: "P-1", verb: "grant_revoke" });
    expect(fake.grantArgs[0]!.verb).toBe("grant_revoke");
  });

  it("shows 13h's words for an expired code, and Try again asks a new code", async () => {
    const fake = rig();
    fake.fail("grantClear", "refused", "the confirm code expired", 1, "code_expired");
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Give the grant" }));
    const a = block("alpha");
    expect(await a.findByText("draco-desk refused it.")).toBeTruthy();
    expect(a.getByText(/Its confirm code had expired, so nothing changed\. Press again to get a new one\./)).toBeTruthy();
    // The control is back, and no code is on the page.
    expect(a.getByRole("button", { name: "Give the grant" })).toBeTruthy();
    await user.click(a.getByRole("button", { name: "Try again" }));
    expect(await a.findByRole("button", { name: "End the grant" })).toBeTruthy();
    expect(fake.count("confirmCode")).toBe(2);
    expect(fake.confirmArgs[1]!.command_id).not.toBe(fake.confirmArgs[0]!.command_id);
    expect(fake.grantArgs[1]!.args.code).not.toBe(fake.grantArgs[0]!.args.code);
  });

  it("words any other refusal by refusalLine", async () => {
    const fake = rig();
    fake.fail("grantClear", "refused", "the code was already used", 1, "code_used");
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Give the grant" }));
    const a = block("alpha");
    expect(await a.findByText("draco-desk refused it.")).toBeTruthy();
    expect(a.getByText(/This confirm code cannot be used \(code_used\)\. Confirm again\./)).toBeTruthy();
  });

  it("shows Not connected, Nothing was sent and Retry now after unreachable on the ask, and asks again with a new command ID", async () => {
    const fake = rig();
    fake.fail("confirmCode", "unreachable", "no route", 1);
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Give the grant" }));
    const a = block("alpha");
    expect(await a.findByText("Not connected to draco-desk. Nothing was sent. You can press again once it’s back.")).toBeTruthy();
    expect(fake.count("grantClear")).toBe(0);
    // 13h: the line marks its waiting press, which keeps its row out of the page's dim (`shell.css`).
    expect(document.querySelector('.grant-line[data-press="down"]')).not.toBeNull();
    await user.click(a.getByRole("button", { name: "Retry now" }));
    expect(await a.findByRole("button", { name: "End the grant" })).toBeTruthy();
    expect(document.querySelector('.grant-line[data-press="down"]')).toBeNull();
    expect(fake.confirmArgs).toHaveLength(2);
    expect(fake.confirmArgs[1]!.command_id).not.toBe(fake.confirmArgs[0]!.command_id);
  });

  it("shows It may not have arrived after unreachable on the spend, and Retry now spends the same code with the same ID", async () => {
    const fake = rig();
    fake.fail("grantClear", "unreachable", "no route", 1);
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Give the grant" }));
    const a = block("alpha");
    expect(await a.findByText("Not connected to draco-desk. It may not have arrived. Retry sends the same one again.")).toBeTruthy();
    await user.click(a.getByRole("button", { name: "Retry now" }));
    expect(await a.findByRole("button", { name: "End the grant" })).toBeTruthy();
    expect(fake.count("confirmCode")).toBe(1);
    expect(fake.grantArgs).toHaveLength(2);
    expect(fake.grantArgs[1]!.args).toEqual(fake.grantArgs[0]!.args);
  });

  it("reads requests once on subject_moved, drops the press, and shows the server's text with no Try again", async () => {
    const fake = rig();
    fake.fail(
      "grantClear",
      "refused",
      "project P-1 already holds the clear grant (generation 1)",
      1,
      "subject_moved",
    );
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Give the grant" }));
    const a = block("alpha");
    expect(await a.findByText("draco-desk refused it.")).toBeTruthy();
    expect(a.getByText(/project P-1 already holds the clear grant \(generation 1\)/)).toBeTruthy();
    expect(a.queryByRole("button", { name: "Try again" })).toBeNull();
    await waitFor(() => expect(fake.count("requests")).toBe(1));
  });

  it("leaves a down kind to the banner: no refused line", async () => {
    const fake = rig();
    fake.fail("confirmCode", "unauthorized", "this device was revoked; pair it again", 1);
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Give the grant" }));
    await waitFor(() => expect(fake.count("confirmCode")).toBe(1));
    const a = block("alpha");
    expect(a.queryByText(/refused it\./)).toBeNull();
    expect(a.queryByText(/Not connected to/)).toBeNull();
  });

  it("never puts the confirm code in the DOM, in storage or in the page's address", async () => {
    const fake = rig();
    fake.nextCode = "pfc1-" + "c".repeat(32);
    const user = await boot13(fake);
    await user.click(block("alpha").getByRole("button", { name: "Give the grant" }));
    await user.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Give the grant" }));
    await block("alpha").findByRole("button", { name: "End the grant" });
    const code = fake.grantArgs[0]!.args.code;
    expect(code).toMatch(/^pfc1-/);
    expect(document.body.innerHTML).not.toContain(code);
    expect(document.body.innerHTML).not.toContain("pfc1-");
    expect(JSON.stringify({ ...window.localStorage })).not.toContain("pfc1-");
    expect(JSON.stringify({ ...window.sessionStorage })).not.toContain("pfc1-");
    expect(window.location.href).not.toContain("pfc1-");
  });
});

describe("the grant line sets no timer", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("opens, gives and ends with `vi.getTimerCount()` at 0", async () => {
    const fake = rig();
    render(<App transport={fake} />);
    const advance = async (ms: number) => {
      await act(async () => {
        await vi.advanceTimersByTimeAsync(ms);
      });
    };
    await advance(0);
    await act(async () => {
      fake.requestFrame(requestFrames.requests([], null, []));
    });
    const a = within(screen.getByRole("group", { name: "alpha" }));
    fireEvent.click(a.getByRole("button", { name: /What it allows/ }));
    await advance(0);
    fireEvent.click(a.getByRole("button", { name: "Give the grant" }));
    await advance(0);
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Give the grant" }));
    await advance(0);
    expect(a.getByRole("button", { name: "End the grant" })).toBeTruthy();
    fireEvent.click(a.getByRole("button", { name: "End the grant" }));
    await advance(0);
    expect(a.getByText("Off")).toBeTruthy();
    expect(vi.getTimerCount()).toBe(0);
  });
});
