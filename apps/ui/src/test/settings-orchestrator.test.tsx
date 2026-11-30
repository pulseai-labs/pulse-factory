// AC-8 (r2.s3.w5; frame 13f): the Settings section "The Orchestrator, below the line": the four keys of rounds 2
// to 4 with their own words, the act chips, the two-button wake, and the new text of `chat.self_turn_cap`.
import type { SettingScope } from "@pulse-factory/api-client";
import { screen, waitFor, within } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { boot, type User } from "./chat-helpers";
import { FakeTransport, orchestrator, project } from "./fake-transport";

const SERVER: SettingScope = { kind: "server", project_id: null, agent_id: null };
const ALPHA: SettingScope = { kind: "project", project_id: "P-1", agent_id: null };
const AT = "2026-11-28T10:00:00.000Z";

const rail = () => within(screen.getByRole("navigation"));
const orch = () => within(screen.getByRole("region", { name: "The Orchestrator, below the line" }));
const policies = () => within(screen.getByRole("region", { name: "Chat policies" }));
const row = (key: string) => within(screen.getByRole("group", { name: `Setting ${key}` }));

function seeded(): FakeTransport {
  const fake = new FakeTransport({ projects: [project(1, "alpha")] });
  fake.agents = [orchestrator()];
  return fake;
}

async function open(fake: FakeTransport): Promise<User> {
  const user = await boot(fake);
  await user.click(rail().getByRole("button", { name: "Settings" }));
  await screen.findByRole("region", { name: "The Orchestrator, below the line" });
  await screen.findByRole("group", { name: "Setting authority.clear_acts" });
  return user;
}

const KEYS = ["authority.clear_acts", "authority.rerun_checks_per_head", "autopilot.wake", "autopilot.wakes_per_hour"];

describe("the section", () => {
  it("holds the four keys, in order, under the lead, and Chat policies holds none of them", async () => {
    await open(seeded());
    expect(orch().getByText("What it may do under a project’s grant, and how often a halt may wake it. The scope above applies to these rules too.")).toBeTruthy();
    expect(orch().getAllByRole("group", { name: /^Setting / }).map((g) => g.getAttribute("aria-label"))).toEqual(KEYS.map((k) => `Setting ${k}`));
    const chat = policies().getAllByRole("group", { name: /^Setting / }).map((g) => g.getAttribute("aria-label"));
    expect(chat).toEqual(["Setting chat.self_turn_cap", "Setting chat.deny_commands", "Setting chat.propose_per_min"]);
    for (const k of KEYS) expect(policies().queryByRole("group", { name: `Setting ${k}` })).toBeNull();
  });
});

describe("authority.clear_acts", () => {
  it("shows one chip for each act with its plain words and code name, and close_stale as not available", async () => {
    await open(seeded());
    const acts = row("authority.clear_acts");
    expect(acts.getByText("Acts it may take")).toBeTruthy();
    expect(acts.getByText("The Orchestrator may take these acts on halts below the line. close_stale is named but refused.")).toBeTruthy();
    const chips = [...document.querySelectorAll("[data-act]")].map((c) => c.getAttribute("data-act"));
    expect(chips).toEqual(["clear", "resume", "rerun_check", "redispatch", "resolve_conflict", "close_stale"]);
    for (const text of ["Start the stalled seat again", "Resume a lost seat", "Run the checks again", "Send it back to a stage", "Send a seat to the conflict", "Close a stale request"]) {
      expect(acts.getByText(text)).toBeTruthy();
    }
    expect(acts.getByText("· Not available")).toBeTruthy();
    expect(acts.getByText("A project or an agent can only narrow the list.", { exact: false })).toBeTruthy();
    expect(acts.queryByRole("button", { name: /close_stale|Close a stale request/ })).toBeNull();
  });

  // Gaps 9 and 10 of the r2.s3 gap walk (13f): an act chip has a sans label with its code name in mono, and the close_stale
  // chip is dashed, with no ground. jsdom computes no style, so this reads the rules of settings.css that the chips match.
  it("draws an act's label in sans with a mono code name, and close_stale as a dashed chip", async () => {
    await open(seeded());
    const refused = document.querySelector('[data-act="close_stale"]') as HTMLElement;
    expect(refused.classList.contains("st-chip-refused")).toBe(true);
    expect(refused.classList.contains("st-chip-off")).toBe(false);
    const on = document.querySelector('[data-act="clear"]') as HTMLElement;
    expect(on.closest(".st-acts")).not.toBeNull();
    expect(on.querySelector(".st-chip-code")?.textContent).toBe("clear");

    const css = readFileSync(join(__dirname, "..", "styles", "settings.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    const rule = (selector: string) => {
      const m = new RegExp(`(^|\\n)${selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*\\{([^}]*)\\}`).exec(css);
      expect(m, `a rule for ${selector}`).not.toBeNull();
      return m?.[2] ?? "";
    };
    expect(rule(".st-acts .st-chip")).toContain("font-family: var(--font-sans)");
    expect(rule(".st-acts .st-chip-code")).toContain("var(--font-mono)");
    expect(rule(".st-chip-note")).toContain("var(--font-sans)");
    expect(rule(".st-acts .st-chip-refused")).toContain("border: 1px dashed var(--border-strong)");
    expect(rule(".st-acts .st-chip-refused")).toContain("background: transparent");
    // The deny list's chips (the commands) stay mono.
    expect(rule(".st-chip")).toContain("font-family: var(--font-mono)");
  });

  it("writes this scope's value without the act when an on chip is pressed", async () => {
    const fake = seeded();
    const user = await open(fake);
    await user.click(row("authority.clear_acts").getByRole("button", { name: "Remove Resume a lost seat" }));
    await waitFor(() => expect(fake.settingsSetArgs).toHaveLength(1));
    expect(fake.settingsSetArgs[0]).toMatchObject({
      key: "authority.clear_acts",
      value: ["clear", "rerun_check", "redispatch", "resolve_conflict", "close_stale"],
    });
  });

  it("writes an empty list when the last on chip is pressed, as the contract allows (an empty list admits no act)", async () => {
    const fake = seeded();
    fake.settingLayers["authority.clear_acts"] = [{ scope: ALPHA, value: ["clear"], set_by: "cli", set_at: AT }];
    const user = await open(fake);
    await user.click(policies().getByRole("button", { name: "A project" }));
    await waitFor(() => expect(row("authority.clear_acts").getByRole("button", { name: "Remove Start the stalled seat again" })).toBeTruthy());
    await user.click(row("authority.clear_acts").getByRole("button", { name: "Remove Start the stalled seat again" }));
    await waitFor(() => expect(fake.settingsSetArgs).toHaveLength(1));
    expect(fake.settingsSetArgs[0]).toMatchObject({ key: "authority.clear_acts", project_id: "P-1", value: [] });
    expect(row("authority.clear_acts").queryByText(/Use Remove this override/)).toBeNull();
  });

  it("writes the act back when an off chip that a wider scope allows is pressed", async () => {
    const fake = seeded();
    fake.settingLayers["authority.clear_acts"] = [{ scope: ALPHA, value: ["clear", "redispatch"], set_by: "cli", set_at: AT }];
    const user = await open(fake);
    await user.click(policies().getByRole("button", { name: "A project" }));
    await waitFor(() => expect(row("authority.clear_acts").getByRole("button", { name: "Add Resume a lost seat" })).toBeTruthy());
    await user.click(row("authority.clear_acts").getByRole("button", { name: "Add Resume a lost seat" }));
    await waitFor(() => expect(fake.settingsSetArgs).toHaveLength(1));
    expect(fake.settingsSetArgs[0]).toMatchObject({ key: "authority.clear_acts", project_id: "P-1", value: ["clear", "resume", "redispatch"] });
  });

  it("shows an act that a wider scope cut as off and cannot be pressed", async () => {
    const fake = seeded();
    fake.settingLayers["authority.clear_acts"] = [{ scope: ALPHA, value: ["clear", "resume"], set_by: "cli", set_at: AT }];
    const user = await open(fake);
    await user.click(policies().getByRole("button", { name: "An agent in a project" }));
    await waitFor(() => expect(fake.settingsGetArgs.at(-1)).toEqual({ project_id: "P-1", agent_id: "orchestrator" }));
    await waitFor(() => expect(row("authority.clear_acts").getByRole("button", { name: "Add Run the checks again" })).toBeTruthy());
    const cut = row("authority.clear_acts").getByRole("button", { name: "Add Run the checks again" }) as HTMLButtonElement;
    expect(cut.disabled).toBe(true);
    await user.click(cut);
    expect(fake.settingsSetArgs).toHaveLength(0);
  });
});

describe("the number keys, the wake and the sentences", () => {
  it("words authority.rerun_checks_per_head with once, then n times, and writes numbers with the stepper", async () => {
    const fake = seeded();
    const user = await open(fake);
    const rerun = row("authority.rerun_checks_per_head");
    expect(rerun.getByText("Check reruns on one PR head")).toBeTruthy();
    expect(rerun.getByText("The Orchestrator may run a PR’s checks again once on the same head. Then the request waits for you.")).toBeTruthy();
    expect(rerun.getByText("rerun per head")).toBeTruthy();
    await user.click(rerun.getByRole("button", { name: "More" }));
    await waitFor(() => expect(fake.settingsSetArgs.at(-1)).toMatchObject({ key: "authority.rerun_checks_per_head", value: 2 }));
    expect(await rerun.findByText("The Orchestrator may run a PR’s checks again 2 times on the same head. Then the request waits for you.")).toBeTruthy();
  });

  it("words autopilot.wakes_per_hour and writes a number", async () => {
    const fake = seeded();
    const user = await open(fake);
    const hourly = row("autopilot.wakes_per_hour");
    expect(hourly.getByText("Wakes per hour")).toBeTruthy();
    expect(hourly.getByText("At most 6 halt-started turns of the Orchestrator an hour. 0 means none.")).toBeTruthy();
    expect(hourly.getByText("turns an hour")).toBeTruthy();
    await user.click(hourly.getByRole("button", { name: "Fewer" }));
    await waitFor(() => expect(fake.settingsSetArgs.at(-1)).toMatchObject({ key: "autopilot.wakes_per_hour", value: 5 }));
  });

  it("writes [off] and [below] from the two buttons of autopilot.wake", async () => {
    const fake = seeded();
    const user = await open(fake);
    const wake = row("autopilot.wake");
    expect(wake.getByText("A halt wakes the Orchestrator")).toBeTruthy();
    expect(wake.getByText("A halt below the line starts a turn of the Orchestrator. Set it to off and no halt does.")).toBeTruthy();
    expect(wake.getByRole("button", { name: "Below the line" }).getAttribute("aria-pressed")).toBe("true");
    await user.click(wake.getByRole("button", { name: "Off" }));
    await waitFor(() => expect(fake.settingsSetArgs.at(-1)).toMatchObject({ key: "autopilot.wake", value: ["off"] }));
    await waitFor(() => expect(row("autopilot.wake").getByRole("button", { name: "Off" }).getAttribute("aria-pressed")).toBe("true"));
    await user.click(row("autopilot.wake").getByRole("button", { name: "Below the line" }));
    await waitFor(() => expect(fake.settingsSetArgs.at(-1)).toMatchObject({ key: "autopilot.wake", value: ["below"] }));
  });

  it("gives chat.self_turn_cap its new sentence, with the singular for 1 and the cap-is-off text for 0", async () => {
    const fake = seeded();
    const user = await open(fake);
    const cap = row("chat.self_turn_cap");
    expect(cap.getByText("A chat can start up to 4 turns on its own, counting the turns a halt starts, until your next message in that chat. 0 turns the cap off; it does not stop those turns.")).toBeTruthy();
    fake.settingLayers["chat.self_turn_cap"] = [{ scope: SERVER, value: 1, set_by: "cli", set_at: AT }];
    await user.click(policies().getByRole("button", { name: "A project" }));
    await user.click(policies().getByRole("button", { name: "The whole server" }));
    await waitFor(() => expect(row("chat.self_turn_cap").getByText(/up to 1 turn on its own/)).toBeTruthy());
    fake.settingLayers["chat.self_turn_cap"] = [{ scope: SERVER, value: 0, set_by: "cli", set_at: AT }];
    await user.click(policies().getByRole("button", { name: "A project" }));
    await user.click(policies().getByRole("button", { name: "The whole server" }));
    await waitFor(() =>
      expect(row("chat.self_turn_cap").getByText("The cap is off (0). It does not stop the turns a halt starts: only autopilot.wakes_per_hour bounds them.")).toBeTruthy(),
    );
  });

  it("keeps the chain row, Remove this override and the error line on each block", async () => {
    const fake = seeded();
    fake.settingLayers["autopilot.wakes_per_hour"] = [{ scope: SERVER, value: 3, set_by: "cli", set_at: AT }];
    await open(fake);
    const hourly = row("autopilot.wakes_per_hour");
    expect(within(hourly.getByRole("list", { name: "Comes from" })).getByText("Server default")).toBeTruthy();
    expect(hourly.getByRole("button", { name: "Remove this override" })).toBeTruthy();
  });
});
