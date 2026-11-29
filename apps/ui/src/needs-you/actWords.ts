// The act of a settled request in plain words (13c's approved table; r2.s3.w5, step 15). The words come from the
// stored settle record (`settled`) and the request's cause, never from a block string. `resume` depends on the cause
// (a lost seat starts fresh; a host that did not answer re-attaches, or starts fresh when the host is gone) and on
// `result`, the outcome of the act's effect, which the server leaves out while a re-attach is pending (call 10).
import type { RequestSettled } from "@pulse-factory/api-client";
import type { IconName } from "../ui";

export interface ActWords {
  icon: IconName;
  /** The words before the stage chip, or the whole sentence. */
  before: string;
  /** A stage, drawn as a code chip after `before` (`redispatch`). */
  chip: string | null;
}

const words = (icon: IconName, before: string, chip: string | null = null): ActWords => ({ icon, before, chip });

/** The act's plain words and its icon. An act the table lacks shows its code name. */
export function actWords(settled: RequestSettled, cause: string | undefined): ActWords {
  const failed = settled.result === "failed" || settled.result === "unknown";
  switch (settled.act) {
    case "clear":
      return words("refresh", "Started the seat again");
    case "resume":
      if (cause === "host_unreachable") {
        if (settled.result === "attached") return words("play", "Re-attached to its seat");
        if (settled.result === "gone") return words("refresh", "Started a lost seat fresh");
        if (failed) return words("alert", "Could not re-attach to its seat");
        return words("play", "Re-attaching to its seat");
      }
      return words("refresh", "Started a lost seat fresh");
    case "rerun_check":
      return failed ? words("alert", "Could not run the checks again") : words("refresh", "Ran the checks again");
    case "redispatch":
      return words("chevron-left", "Sent back to ", settled.to_stage ?? null);
    case "resolve_conflict":
      return words("git-branch", "Sent a seat to the conflict");
    default:
      return words("circle-dot", settled.act);
  }
}

/** The words as one string: "Sent back to fix". */
export function plainWords(w: ActWords): string {
  return w.chip === null ? w.before : `${w.before}${w.chip}`;
}

/** The words as a sentence part: the first letter in lower case, for "Settled R-10: started the seat again". */
export function lowerWords(w: ActWords): string {
  const text = plainWords(w);
  return text.charAt(0).toLowerCase() + text.slice(1);
}
