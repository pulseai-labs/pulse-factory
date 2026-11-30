// The text of the Orchestrator's wake bound (r2.s3.w5, steps 11 to 13; the spine's Q14, "The bound for each
// value"). A pure function of the three settings the bound rests on, read from `settings_get` and never a
// constant: the grant line, the Give dialog and the start card's toggle all say it the same way. The text
// never reads "at most 0 turns": a bound of 0 says that no halt starts a turn, and which key says so.

export interface WakeBoundInput {
  /** The word of the resolved `autopilot.wake` list: `below` or `off`. */
  wake: string;
  /** The resolved `autopilot.wakes_per_hour`. */
  perHour: number;
  /** The resolved `chat.self_turn_cap`. */
  cap: number;
}

export interface WakeBound {
  /** The sentences of the bound. */
  text: string;
  /** The line of the three values, in the mono face. */
  values: string;
}

const HOURS_A_DAY = 24;

const turns = (n: number) => (n === 1 ? "turn" : "turns");

export function wakeBound({ wake, perHour, cap }: WakeBoundInput): WakeBound {
  const values = `autopilot.wake ${wake} · autopilot.wakes_per_hour ${perHour} · chat.self_turn_cap ${cap}`;
  if (wake === "off") {
    return { text: "No halt starts a turn of the Orchestrator here: autopilot.wake is off.", values };
  }
  if (perHour <= 0) {
    return { text: "No halt starts a turn of the Orchestrator here: autopilot.wakes_per_hour is 0.", values };
  }
  const lead =
    "A halt below the line can start a turn of the Orchestrator with no one present, and each turn spends tokens.";
  const day = HOURS_A_DAY * perHour;
  if (cap >= 1) {
    return {
      text: `${lead} At most ${cap} such ${turns(cap)} until your next message in that chat, and at most ${perHour} an hour. So at most ${cap} while you are away, and at most ${day} a day if you keep writing.`,
      values,
    };
  }
  return {
    text: `${lead} The self-turn cap is off (chat.self_turn_cap is 0), so only the hourly bound holds: at most ${perHour} ${turns(perHour)} an hour, ${day} a day, even if you write nothing.`,
    values,
  };
}
