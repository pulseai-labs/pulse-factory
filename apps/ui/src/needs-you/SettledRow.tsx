// A settled row of Done today (13a, 13c; r2.s3.w5, step 15): a request the project's Orchestrator settled with
// `settle`. It says who settled it, the act in plain words, the Orchestrator's reason, the side the settle recorded
// and the time. It offers no act. Details opens the facts of the stored record in the row, and reads nothing more.
// The violet edge and the Orchestrator's head tell it from a row the operator answered at a glance. Every word
// the Orchestrator wrote (the reason, a stage) renders as a text node, never as markup (G6).
import type { ProjectRecord, RequestDetail, RequestSummary } from "@pulse-factory/api-client";
import { useState } from "react";
import { parseTime } from "../components/chat-format";
import { clock } from "../components/format";
import { Avatar, Icon, agentLook } from "../ui";
import "../styles/grant.css";
import { questionText } from "./AnsweredRow";
import { actWords } from "./actWords";
import { Facts, KindTag } from "./cards";
import { fieldOf } from "./format";

/** The reason as one line of plain text: a control character (a newline too) becomes a space. */
export function reasonText(reason: string): string {
  // eslint-disable-next-line no-control-regex
  return reason.replace(/[\u0000-\u001f\u007f-\u009f]+/g, " ").replace(/ {2,}/g, " ").trim();
}

/** The facts of the stored record, for Details. A fact that does not exist is left out. */
function recordFacts(request: RequestSummary, detail: RequestDetail | undefined): Array<[string, string]> {
  const settled = request.settled;
  if (settled === undefined) return [];
  const cause = request.cause ?? detail?.decision?.cause;
  const rows: Array<[string, string]> = [["Act", settled.act]];
  const stage = settled.to_stage ?? request.stage;
  if (stage !== "") rows.push(["Stage", stage]);
  rows.push(["Session", settled.session]);
  rows.push(["Grant", `${settled.project} · generation ${settled.generation}`]);
  if (cause !== undefined) rows.push(["Cause", cause]);
  if (cause === "merge_failed" || cause?.startsWith("merge") === true || request.kind === "merge_failed") {
    const body = detail?.body;
    const rule = typeof body === "object" && body !== null && typeof (body as Record<string, unknown>).rule === "string" ? String((body as Record<string, unknown>).rule) : null;
    if (rule !== null) rows.push(["Merge rule", rule]);
    const base = fieldOf("base", request, detail);
    if (base !== null) rows.push(["Base", base]);
  }
  return rows;
}

export function SettledRow(props: {
  request: RequestSummary;
  /** A body held for this request at any revision: the question. */
  body: RequestDetail | undefined;
  /** The detail at the revision it settled at. */
  detail: RequestDetail | undefined;
  spine: string | null;
  projects: ProjectRecord[] | null;
}) {
  const { request, body, detail, spine, projects } = props;
  const settled = request.settled;
  const [open, setOpen] = useState(false);
  if (settled === undefined) return null;
  const decision = detail?.decision ?? body?.decision;
  const projectId = decision?.refs.project ?? settled.project;
  const project = projects?.find((p) => p.id === projectId)?.name ?? projectId;
  const cause = request.cause ?? decision?.cause;
  const act = actWords(settled, cause);
  const at = parseTime(request.answered_at);
  const place = [spine ?? request.run, project].filter((v) => v !== "").join(" · ");
  const summary = request.summary ?? decision?.summary ?? questionText(request, body ?? detail);
  return (
    <li className="ny-ans grant-settled" aria-label={`Settled ${request.id}`}>
      <div className="grant-settled-head">
        <span className="grant-avatar" title="Orchestrator">
          <Avatar agent={agentLook("orchestrator")} size={20} />
        </span>
        <span className="grant-settled-by">Settled by the Orchestrator</span>
        <KindTag kind={request.kind} />
        <span className="grant-settled-place">{place}</span>
        <span className="grant-spacer" />
        <span className="grant-settled-id">{request.id}</span>
      </div>
      <p className="grant-settled-summary">{summary}</p>
      <div className="grant-settled-act">
        <span className="grant-settled-icon">
          <Icon name={act.icon} size={14} />
        </span>
        <span>
          {act.before}
          {act.chip !== null ? <code className="ny-stage">{act.chip}</code> : null}
        </span>
      </div>
      <div className="grant-settled-reason">
        <span className="grant-settled-reason-label">The Orchestrator’s reason</span>
        <span className="grant-settled-reason-text">{reasonText(settled.reason)}</span>
      </div>
      <div className="grant-settled-foot">
        <span className={`grant-pill ${request.line === "above" ? "grant-pill-amber" : "grant-pill-violet"}`}>
          <span className="grant-pill-dot" aria-hidden="true" />
          {request.line === "above" ? "Above the line" : "Below the line"}
        </span>
        {at !== null ? <span className="grant-settled-time">{clock(at)}</span> : null}
        <span className="grant-spacer" />
        <button type="button" className="grant-details" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
          Details
          <Icon name={open ? "chevron-down" : "chevron-right"} size={14} />
        </button>
      </div>
      {open ? <Facts rows={recordFacts(request, detail ?? body)} /> : null}
    </li>
  );
}
