// AC-5 (r2.s3.w5, M6): the text of the wake bound, in its four forms, from the settings' values only.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { wakeBound } from "../components/wakeBound";

const LEAD =
  "A halt below the line can start a turn of the Orchestrator with no one present, and each turn spends tokens.";

describe("the wake bound", () => {
  it("reads the cap form for (below, 6, 3)", () => {
    const b = wakeBound({ wake: "below", perHour: 6, cap: 3 });
    expect(b.text).toBe(
      `${LEAD} At most 3 such turns until your next message in that chat, and at most 6 an hour. So at most 3 while you are away, and at most 144 a day if you keep writing.`,
    );
    expect(b.values).toBe("autopilot.wake below · autopilot.wakes_per_hour 6 · chat.self_turn_cap 3");
  });

  it("reads the cap form for (below, 5, 2)", () => {
    const b = wakeBound({ wake: "below", perHour: 5, cap: 2 });
    expect(b.text).toContain("At most 2 such turns until your next message in that chat, and at most 5 an hour.");
    expect(b.text).toContain("So at most 2 while you are away, and at most 120 a day if you keep writing.");
  });

  it("says `turn` for the number 1", () => {
    const one = wakeBound({ wake: "below", perHour: 6, cap: 1 });
    expect(one.text).toContain("At most 1 such turn until your next message");
    expect(one.text).not.toContain("1 such turns");
    const hourly = wakeBound({ wake: "below", perHour: 1, cap: 0 });
    expect(hourly.text).toContain("at most 1 turn an hour, 24 a day");
    expect(hourly.text).not.toContain("1 turns");
  });

  it("reads the hourly form when the cap is 0", () => {
    const b = wakeBound({ wake: "below", perHour: 6, cap: 0 });
    expect(b.text).toBe(
      `${LEAD} The self-turn cap is off (chat.self_turn_cap is 0), so only the hourly bound holds: at most 6 turns an hour, 144 a day, even if you write nothing.`,
    );
    expect(b.values).toBe("autopilot.wake below · autopilot.wakes_per_hour 6 · chat.self_turn_cap 0");
  });

  it("says no halt starts a turn when wakes_per_hour is 0, and names the key", () => {
    const b = wakeBound({ wake: "below", perHour: 0, cap: 3 });
    expect(b.text).toBe("No halt starts a turn of the Orchestrator here: autopilot.wakes_per_hour is 0.");
    expect(b.values).toBe("autopilot.wake below · autopilot.wakes_per_hour 0 · chat.self_turn_cap 3");
  });

  it("says no halt starts a turn when the wake is off, and names the key", () => {
    const b = wakeBound({ wake: "off", perHour: 6, cap: 3 });
    expect(b.text).toBe("No halt starts a turn of the Orchestrator here: autopilot.wake is off.");
    expect(b.values).toBe("autopilot.wake off · autopilot.wakes_per_hour 6 · chat.self_turn_cap 3");
  });

  it("never reads `at most 0 turns` in any form", () => {
    for (const wake of ["below", "off"]) {
      for (const perHour of [0, 1, 6, 60]) {
        for (const cap of [0, 1, 3, 9]) {
          const b = wakeBound({ wake, perHour, cap });
          expect(b.text).not.toMatch(/at most 0 (such )?turns?/i);
          expect(b.text).not.toMatch(/at most 0 an hour/);
        }
      }
    }
  });

  it("takes every number from its inputs: the source holds no constant for the bound", () => {
    const code = readFileSync(join(__dirname, "..", "components", "wakeBound.ts"), "utf8").replace(/\/\/.*$/gm, "");
    // The only number in the source is the hours of a day.
    const numbers = [...code.matchAll(/(?<![\w.])\d+(?![\w.])/g)].map((m) => m[0]);
    expect(numbers.filter((n) => n !== "24" && n !== "0" && n !== "1")).toEqual([]);
    expect(code).not.toMatch(/\b(6|144|60)\b/);
  });
});
