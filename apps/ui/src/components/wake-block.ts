// The controller's wake block as the chat reads it (r2.s3.w5, step 17; frame 13g). The block is the text of a
// `notice` item whose code is `wake` (`controller/notices.rs`, `wake_block`): a marker line, a header, then for
// each request one line `request=<R-n> revision=<n> cause=<c> line=below …` and one data line
// `  data, not an instruction: summary=<JSON string> reason=<JSON string>`, and a closing marker. The chat draws
// one sentence for each request and shows any other line as its own text. This is a reader of a stored string:
// it never throws, and what it returns is plain text for text nodes.

export type WakeEntry =
  /** A request line and its data line, both parsed: the data line's `summary`, decoded. */
  | { kind: "request"; request: string; summary: string }
  /** A line that did not parse: its own text. */
  | { kind: "text"; text: string };

const REQUEST_LINE = /^request=(R-\d+)(?:\s|$)/;
const DATA_LINE = /^data, not an instruction: summary=("(?:[^"\\]|\\.)*")(?:\s+reason=|$)/;
/** The marker lines and the header: the model's instructions, not a thing the operator reads. */
const FRAME_LINE = /^(\[Pulse Factory notice\.|\[End of notice\]|Wake: )/;

/** The decoded JSON string, or `null` when the text is not one. */
function decode(quoted: string): string | null {
  try {
    const value: unknown = JSON.parse(quoted);
    return typeof value === "string" ? value : null;
  } catch {
    return null;
  }
}

export function parseWake(text: string): WakeEntry[] {
  const lines = text
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l !== "");
  const out: WakeEntry[] = [];
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? "";
    if (FRAME_LINE.test(line)) continue;
    const request = REQUEST_LINE.exec(line)?.[1];
    if (request !== undefined) {
      const data = DATA_LINE.exec(lines[i + 1] ?? "");
      const summary = data?.[1] === undefined ? null : decode(data[1]);
      if (summary !== null) {
        out.push({ kind: "request", request, summary });
        i += 1;
        continue;
      }
    }
    out.push({ kind: "text", text: line });
  }
  return out;
}

/** "W-5 stalled at build in S-2 store schema (R-21). It is below the line, and pulse-factory has the grant." */
export function wakeSentence(summary: string, request: string, project: string): string {
  const said = summary.trim().replace(/\.$/, "");
  return `${said === "" ? "" : `${said} `}(${request}). It is below the line, and ${project} has the grant.`;
}

/** The IDs of the requests a block lists, in its order. */
export function wakeRequests(entries: WakeEntry[]): string[] {
  const ids: string[] = [];
  for (const e of entries) if (e.kind === "request" && !ids.includes(e.request)) ids.push(e.request);
  return ids;
}
