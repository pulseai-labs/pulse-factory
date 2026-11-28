// The line row of a request card (13a, 13b; r2.s3.w5, step 14): which side of the line the request is on, and what
// that means for the operator. Above the line only the operator settles it. Below the line, a project with a live
// grant has the Orchestrator told (and the row says when), and a project with none offers the grant, which opens the
// Give dialog in place. The row never takes a button from the card: every act the card has stays enabled.
// A summary with no `line` (an older server) draws no row. The texts are the frames' own; the project's name and the
// times come from the lists the app holds, never from a block string. The card's dock form is the same row, a little
// tighter (13b's dock column).
import type { RequestSummary } from "@pulse-factory/api-client";
import type { ReactNode } from "react";
import { GrantPressState } from "../components/GrantLine";
import { clock } from "../components/format";
import { Avatar, agentLook } from "../ui";
import "../styles/grant.css";
import type { CardEnv } from "./cards";

function Pill(props: { tone: "amber" | "violet"; children: string }) {
  return (
    <span className={`grant-pill grant-pill-${props.tone}`}>
      <span className="grant-pill-dot" aria-hidden="true" />
      {props.children}
    </span>
  );
}

export function LineRow(props: { request: RequestSummary; env: CardEnv }) {
  const { request, env } = props;
  const line = request.line;
  if (line !== "above" && line !== "below") return null;
  const grant = env.grant;
  const compact = env.compact;
  const cls = `grant-linerow${compact ? " grant-linerow-compact" : ""}`;
  if (line === "above") {
    return (
      <div className={cls} data-testid="line-row" data-line="above">
        <Pill tone="amber">Above the line</Pill>
        <div className="grant-linerow-text">
          <span>Only you can settle this. It waits for you.</span>
        </div>
      </div>
    );
  }
  const waits = (text: string, button?: ReactNode) => (
    <div className={cls} data-testid="line-row" data-line="below">
      <Pill tone="violet">Below the line</Pill>
      <div className="grant-linerow-text">
        <span>{text}</span>
      </div>
      {button ?? null}
    </div>
  );
  const run = grant?.runs?.runs.find((r) => r.id === request.run);
  const projectId = env.detail?.decision?.refs.project ?? run?.project_id ?? null;
  const name = projectId === null ? null : (env.projects?.find((p) => p.id === projectId)?.name ?? projectId);
  if (grant?.os != null && grant.os !== "linux") return waits("The Orchestrator settles nothing on this server yet. It waits for you.");
  if (run?.halted_reason != null) return waits("The run is halted, so the Orchestrator takes no act on it. It waits for you.");
  if (projectId === null || name === null) {
    return waits(`The Orchestrator could settle this, but run ${request.run} has no project. It waits for you.`);
  }
  const live = grant?.grants[projectId];
  if (live !== undefined) {
    const at = request.woken_at === undefined ? null : Date.parse(request.woken_at);
    return (
      <div className={cls} data-testid="line-row" data-line="below">
        <Pill tone="violet">Below the line</Pill>
        <div className="grant-linerow-text">
          <span className="grant-linerow-told">
            {at !== null && !Number.isNaN(at) ? (
              <>
                <span className="grant-linerow-avatar" title="Orchestrator">
                  <Avatar agent={agentLook("orchestrator")} size={20} />
                </span>
                <span>
                  {"The Orchestrator was told at "}
                  <span className="grant-time">{clock(at)}</span>
                  {` and may settle it under ${name}’s grant. You can still act.`}
                </span>
              </>
            ) : (
              <span>{`The Orchestrator may settle it under ${name}’s grant. You can still act.`}</span>
            )}
          </span>
        </div>
      </div>
    );
  }
  const press = grant?.lines[projectId];
  const busy = press?.phase === "asking" || press?.phase === "spending";
  const waiting = press?.phase === "ask_unreachable" || press?.phase === "spend_unreachable";
  const button = busy ? (
    <button type="button" className="grant-working" disabled>
      <span className="grant-ring" aria-hidden="true" />
      Giving…
    </button>
  ) : (
    <button
      type="button"
      className="grant-give"
      disabled={waiting}
      onClick={() => grant?.onAskGive({ id: projectId, name })}
    >
      {`Give ${name} the grant…`}
    </button>
  );
  return (
    <>
      {waits(`The Orchestrator could settle this, but ${name} has no grant. It waits for you.`, button)}
      {press !== undefined && grant !== undefined ? (
        <GrantPressState line={press} serverName={env.serverName} onRetry={() => grant.onRetry(projectId)} />
      ) : null}
    </>
  );
}
