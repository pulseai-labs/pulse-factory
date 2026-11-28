// d38: the Orchestrator settles a halt below the line, from the app. The page in headless Chromium, through
// `pf-client-bridge`, against the real controller, API and engine on the paper package `paper-settle` (the package of d35).
// `scripts/demo/ui-orchestrator-settles.sh` builds the env, starts the controller and the bridge, adds the project and
// starts the Orchestrator session S-1 from the CLI, and runs this file as its one journey. The page is the paired device `D-1`.
//
// The journey (the script prints the `step <n>:` lines; the first and the last are the script's own):
//   2. Projects: the line of P-1 reads "Off"; "What it allows" opens with the allows text and the bound at the built-ins; Give the
//      grant opens the dialog; its Give the grant makes exactly two calls, `confirm_code` then `grant_clear`; the line reads
//      "On since <time> · given from <device>";
//   3. the chat of S-1: its start card shows no toggle (the grant is live); one press on Start workflow arms the run;
//   4. the script ends S-1 and starts S-2 (the newest live session takes the wake);
//   5. Needs you: the question of `item-2` is above the line; after two stalls the stall is woken and settled by the child below S-2,
//      and Done today shows its settled row, with no act button;
//   6. the question is answered in one press (type `go`, Send): `confirm_code` then `answer`;
//   7. Projects: End the grant (one press: `confirm_code` then `grant_revoke`) shows "Ending…" and then "Off"; the script's
//      wrapper then makes its second settle, which the server refuses.
// Last it checks that no token, pairing code or confirm code is anywhere the page can see, and that no request left the
// bridge's origin.
import { expect, test, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

test.setTimeout(190_000);

function need(name: string): string {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set: run this through scripts/demo/ui-orchestrator-settles.sh`);
  return value;
}

const HEX64 = /\b[0-9a-f]{64}\b/;
const DEVICE = "d38 browser";
/** The two stalls are one minute each (the stage's stall limit is the floor): the settled row comes after about two minutes. */
const SETTLE_MS = 150_000;

declare global {
  interface Window {
    __notifications: Array<{ title: string; body: string }>;
  }
}

test("give the grant, arm from the card, see the stall settled below the line, answer the question above it, end the grant", async ({ page }) => {
  const base = need("PF_BRIDGE_URL");
  const origin = new URL(base).origin;
  const code = need("PF_CODE");
  need("PF_STATE_DIR");
  const deviceFile = path.join(need("PF_BRIDGE_STATE"), "device.json");
  const switchScript = need("PF_D38_SWITCH");
  const chatDir = need("PF_D38_CHAT");

  // The bridge shows no notification of the Mac: a recorder stands in, as in d33.
  await page.addInitScript(() => {
    window.__notifications = [];
    class Recorder {
      static permission = "granted";
      static requestPermission = () => Promise.resolve("granted");
      onclick: ((event: unknown) => void) | null = null;
      constructor(title: string, options?: { body?: string }) {
        window.__notifications.push({ title, body: options?.body ?? "" });
      }
      close(): void {}
    }
    Object.defineProperty(window, "Notification", { value: Recorder, configurable: true, writable: true });
  });

  const requests: string[] = [];
  const consoleText: string[] = [];
  const answers: string[] = [];
  const confirmCodes: string[] = [];
  /** The verbs the page called that matter here, in order. */
  const acts: string[] = [];
  const verbs = /^\/bridge\/verbs\/(confirm_code|answer|ack|arm|grant_clear|grant_revoke)$/;
  page.on("request", (r) => {
    requests.push(r.url());
    const verb = verbs.exec(new URL(r.url()).pathname)?.[1];
    if (verb !== undefined) acts.push(verb);
  });
  page.on("console", (m) => consoleText.push(m.text()));
  page.on("pageerror", (e) => consoleText.push(String(e)));
  page.on("response", (r) => {
    const route = new URL(r.url()).pathname;
    if (!route.startsWith("/bridge/") || route === "/bridge/stream") return;
    r.text().then(
      (t) => {
        if (route === "/bridge/verbs/confirm_code") {
          const issued = (JSON.parse(t) as { ok: boolean; result?: { code?: string | null } }).result?.code;
          if (issued) confirmCodes.push(issued);
        } else {
          answers.push(t);
        }
      },
      () => {},
    );
  });

  const rail = (name: string) => page.getByRole("navigation").getByRole("button", { name });
  const main = page.getByRole("main");
  const dialog = page.getByRole("dialog");
  const line = main.locator(".grant-line").first();
  const openList = main.getByRole("list", { name: "Open requests" });
  const doneList = main.getByRole("list", { name: "Done today" });

  /** The calls a press made since `before`: the ask and the act (a stream's `notice_ack` is no part of a press). */
  const since = (before: number) => acts.slice(before);

  // Pair as "d38 browser", open Projects (the app opens on it).
  await page.goto(base);
  const pairCode = page.getByLabel("Pairing code");
  await expect(pairCode.or(page.getByRole("navigation"))).toBeVisible();
  if (await pairCode.isVisible()) {
    await pairCode.fill(code);
    await page.getByLabel("Device name").fill(DEVICE);
    await page.getByRole("button", { name: "Pair" }).click();
    await expect(page.getByRole("heading", { name: /^Connected to .+/ })).toBeVisible();
    await page.getByRole("button", { name: "Open Pulse Factory" }).click();
  }
  await expect(page.getByRole("navigation")).toBeVisible();

  // 2. Projects: Off; What it allows; Give the grant, two calls; On since.
  await expect(main.getByRole("button", { name: "Add a project" })).toBeVisible();
  await expect(line).toBeVisible();
  await expect(line.getByText("Orchestrator grant")).toBeVisible();
  await expect(line.getByText("Off", { exact: true })).toBeVisible();
  expect(acts, "no grant call before the press").toEqual([]);
  await line.getByRole("button", { name: "What it allows" }).click();
  await expect(line.getByText(/The Orchestrator may settle halts below the line in this project/)).toBeVisible();
  await expect(line.getByText(/autopilot\.wake below · autopilot\.wakes_per_hour 6 · chat\.self_turn_cap \d+/)).toBeVisible();
  await expect(line.getByText(/A halt below the line can start a turn of the Orchestrator with no one present/)).toBeVisible();
  await line.getByRole("button", { name: "What it allows" }).click();
  await line.getByRole("button", { name: "Give the grant" }).click();
  await expect(dialog).toBeVisible();
  expect(acts, "opening the dialog makes no grant call").toEqual([]);
  const giveFrom = acts.length;
  await dialog.getByRole("button", { name: "Give the grant" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(line.getByText("On since")).toBeVisible();
  await expect(line).toContainText(`given from ${DEVICE}`);
  expect(since(giveFrom), "one press: confirm_code, then grant_clear").toEqual(["confirm_code", "grant_clear"]);
  console.log(`step 2: Projects: the line of P-1 read Off, What it allows opened with the bound, and Give the grant made confirm_code and grant_clear: On since, given from ${DEVICE}`);

  // 3. S-1's chat: the start card shows no toggle (the grant is live); one press on Start workflow arms the run.
  await page.getByRole("region", { name: "Sidebar" }).getByRole("button", { name: /Orchestrator session in alpha/ }).click();
  const card = page.getByTestId("start-card");
  await expect(card).toBeVisible({ timeout: 30_000 });
  await expect(card.getByRole("checkbox")).toHaveCount(0);
  await expect(card.getByText(/Also give the Orchestrator the grant/)).toHaveCount(0);
  const armFrom = acts.length;
  await card.getByTestId("start-workflow").click();
  await expect(card.getByTestId("start-outcome").getByText("Started")).toBeVisible({ timeout: 30_000 });
  expect(since(armFrom), "the grant is live: the press is the arm's two calls and no more").toEqual(["confirm_code", "arm"]);
  await expect(card.getByTestId("start-grant-given")).toHaveCount(0);
  console.log("step 3: S-1's start card showed no toggle; one press on Start workflow made confirm_code and arm, and the run started");

  // 4. The script ends S-1 and starts S-2: the newest live session takes the wake.
  execFileSync(switchScript, [], { env: process.env, stdio: ["ignore", "ignore", "pipe"] });
  console.log("step 4: S-1 ended and S-2 started (launch 2 of the chat wrapper)");

  // 5. Needs you: the question above the line; after two stalls, the settled row in Done today.
  await rail("Needs you").click();
  await expect(main.getByRole("heading", { level: 2, name: "Needs you" })).toBeVisible();
  const question = openList.locator('article[data-kind="stop"]').first();
  await expect(question).toBeVisible({ timeout: 60_000 });
  const questionId = ((await question.getAttribute("aria-label")) ?? "").replace(/^Request /, "");
  expect(questionId).toMatch(/^R-\d+$/);
  await expect(question.getByText("Above the line")).toBeVisible();
  await expect(question.getByText("Only you can settle this. It waits for you.")).toBeVisible();
  const settledRow = doneList.locator('li[aria-label^="Settled "]').first();
  await expect(settledRow).toBeVisible({ timeout: SETTLE_MS });
  const stallId = ((await settledRow.getAttribute("aria-label")) ?? "").replace(/^Settled /, "");
  expect(stallId).toMatch(/^R-\d+$/);
  expect(stallId).not.toBe(questionId);
  await expect(settledRow.getByText("Settled by the Orchestrator")).toBeVisible();
  await expect(settledRow.getByText("Started the seat again")).toBeVisible();
  await expect(settledRow.getByText("The Orchestrator’s reason")).toBeVisible();
  await expect(settledRow.getByText("paper demo: the stall is cleared")).toBeVisible();
  await expect(settledRow.getByText("Below the line")).toBeVisible();
  await expect(settledRow.locator(".grant-settled-time")).toHaveText(/^\d{2}:\d{2}$/);
  // It offers no act: its one button is Details.
  await expect(settledRow.getByRole("button")).toHaveText(["Details"]);
  // The stall's card left Open requests, and the question is still there.
  await expect(openList.locator(`article[aria-label="Request ${stallId}"]`)).toHaveCount(0);
  await expect(question).toBeVisible();
  console.log(`step 5: the question ${questionId} is above the line and waits for the operator; the stall ${stallId} was woken and settled by the Orchestrator below the line: its settled row is in Done today`);

  // 6. The question: type go, Send, one press.
  const answerFrom = acts.length;
  await question.getByLabel("Another answer").fill("go");
  expect(since(answerFrom), "no call before the press").toEqual([]);
  await question.getByRole("button", { name: "Send", exact: true }).click();
  await expect(openList.locator(`article[aria-label="Request ${questionId}"]`)).toHaveCount(0);
  await expect(dialog).toHaveCount(0);
  expect(since(answerFrom), "one press: confirm_code, then answer").toEqual(["confirm_code", "answer"]);
  const answered = doneList.locator(`li[aria-label="Answered ${questionId}"]`);
  await expect(answered).toContainText("Typed go");
  await expect(answered).toContainText(DEVICE);
  console.log(`step 6: the question ${questionId} was answered in one press (confirm_code, answer): Done today reads Typed go, ${DEVICE}`);

  // 7. Projects: End the grant, one press; Ending…, then Off. Then the wrapper's second settle, which the server refuses.
  await rail("Projects").click();
  await expect(line).toBeVisible();
  await expect(line.getByText("On since")).toBeVisible();
  const endFrom = acts.length;
  // The revoke waits a moment on its way to the bridge, so the working state is on the page long enough to be seen.
  await page.route("**/bridge/verbs/grant_revoke", async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 700));
    await route.continue();
  });
  await line.getByRole("button", { name: "End the grant" }).click();
  await expect(line.getByText("Ending…")).toBeVisible();
  await expect(line.getByText("Off", { exact: true })).toBeVisible();
  expect(since(endFrom), "one press: confirm_code, then grant_revoke").toEqual(["confirm_code", "grant_revoke"]);
  await expect(line.getByRole("button", { name: "Give the grant" })).toBeVisible();
  fs.writeFileSync(path.join(chatDir, "after-revoke"), "");
  await expect.poll(() => fs.existsSync(path.join(chatDir, "settle-again.rc")), { message: "the second settle of the stall", timeout: 30_000 }).toBe(true);
  expect(fs.readFileSync(path.join(chatDir, "settle-again.rc"), "utf8").trim(), "the settle after the revoke is refused").not.toBe("0");
  expect(fs.readFileSync(path.join(chatDir, "settle-again.err"), "utf8")).toContain("holds no live clear grant");
  console.log("step 7: End the grant made confirm_code and grant_revoke, the line read Off, and the child's second settle was refused (the project holds no live clear grant)");

  // Secrets: every request went to the bridge's origin, and the device token, the pairing code and every confirm code the
  // bridge answered are in no storage, cookie, IndexedDB name, console line, request URL or the DOM.
  const foreign = requests.filter((u) => !u.startsWith(`${origin}/`) && !u.startsWith("data:"));
  expect(foreign, "requests to an origin other than the bridge's").toEqual([]);
  const token = (JSON.parse(fs.readFileSync(deviceFile, "utf8")) as { token: string }).token;
  expect(token).toMatch(/^[0-9a-f]{64}$/);
  expect(confirmCodes.length, "one confirm code for each press: grant, arm, answer, revoke").toBe(4);
  for (const c of confirmCodes) expect(c).toMatch(/^pfc1-[0-9a-f]{32}$/);
  const kept = await visibleState(page);
  const dom = await page.content();
  const secrets: Array<[string, string]> = [
    ["the device token", token],
    ["the pairing code", code],
    ...confirmCodes.map((c): [string, string] => ["a confirm code", c]),
  ];
  const places: Array<[string, string]> = [
    ["storage, cookie or IndexedDB", kept],
    ["the console", consoleText.join("\n")],
    ["a request URL", requests.join("\n")],
    ["the DOM", dom],
  ];
  for (const [what, secret] of secrets) {
    for (const [where, text] of places) expect(text.includes(secret), `${what} is in ${where}`).toBe(false);
    expect(answers.join("\n").includes(secret), `${what} is in a bridge answer`).toBe(false);
  }
  expect(kept).not.toMatch(HEX64);
  expect(consoleText.join("\n")).not.toMatch(HEX64);
  expect(dom).not.toContain("pfc1-");
  console.log("step 8 (the page): no token, pairing code or confirm code in the page's storage, console, URLs or DOM; no request left the bridge");
});

async function visibleState(page: Page): Promise<string> {
  return page.evaluate(async () => {
    const dbs = (await indexedDB.databases()).map((d) => d.name ?? "");
    return JSON.stringify({ local: { ...localStorage }, session: { ...sessionStorage }, cookie: document.cookie, dbs });
  });
}

