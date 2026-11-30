// The grant line of a project (13d, 13h; r2.s3.w5): at the top of each project's block, one line that says
// whether the Orchestrator holds the project's clear grant, who gave it and when, and holds the one control: Give
// the grant (which opens the dialog of 13i) when it is off, End the grant (one press, no dialog) when it is on.
// "What it allows" opens a block under the line at once: what the grant allows, the wake bound for the project's
// settings, and the halted-run and confirm-code lines. The press behind both controls is `useGrantAct`: the
// confirm code is fetched and spent with nothing on screen.
import type { ClearGrant } from "@pulse-factory/api-client";
import { useId, useState } from "react";
import { useGrantAct, useGrants, type GrantActs, type GrantPressLine } from "../state/grants";
import { useConnection, useServerName } from "../state/connection";
import { Avatar, Button, Icon, agentLook } from "../ui";
import "../styles/grant.css";
import { BoundBox } from "./BoundBox";
import { GRANT_ALLOWS, GrantDialog } from "./GrantDialog";
import { clock } from "./format";

/** Who gave a grant, as the line says it: "the CLI", or the device's name from its holder label (`device D-1 (MacBook)`). */
export function grantedFrom(granted_by: string): string {
  if (granted_by === "cli") return "the CLI";
  const device = /^device \S+ \((.*)\)$/.exec(granted_by);
  return device?.[1] ?? granted_by;
}

/** The name of an OS the way a sentence says it. */
function osName(os: string): string {
  switch (os) {
    case "macos":
      return "macOS";
    case "windows":
      return "Windows";
    case "linux":
      return "Linux";
    default:
      return os;
  }
}

/** The state under the control after a press: the not-connected lines and a refusal (13h). */
export function GrantPressState(props: { line: GrantPressLine; serverName: string; onRetry(): void }) {
  const { line, serverName, onRetry } = props;
  if (line.phase === "asking" || line.phase === "spending") return null;
  if (line.phase === "ask_unreachable" || line.phase === "spend_unreachable") {
    const text =
      line.phase === "ask_unreachable"
        ? `Not connected to ${serverName}. Nothing was sent. You can press again once it’s back.`
        : `Not connected to ${serverName}. It may not have arrived. Retry sends the same one again.`;
    return (
      <div className="grant-state grant-state-down" role="alert">
        <span className="grant-state-icon">
          <Icon name="refresh" size={14} />
        </span>
        <span className="grant-state-text">{text}</span>
        <Button size="sm" onClick={onRetry}>
          Retry now
        </Button>
      </div>
    );
  }
  return (
    <div className="grant-state grant-state-refused" role="alert">
      <span className="grant-state-icon">
        <Icon name="alert" size={14} />
      </span>
      <span className="grant-state-text">
        <b>{`${serverName} refused it.`}</b>
        {` ${line.message ?? ""}`}
      </span>
      {line.again ? (
        <Button size="sm" onClick={onRetry}>
          Try again
        </Button>
      ) : null}
    </div>
  );
}

/** The control of a grant: the working state while the press runs. */
export function GrantControl(props: {
  grant: ClearGrant | undefined;
  working: GrantPressLine | undefined;
  onGive(): void;
  onEnd(): void;
}) {
  const { grant, working, onGive, onEnd } = props;
  const busy = working?.phase === "asking" || working?.phase === "spending";
  // 13h draws the control off while the press waits for the server to come back: Retry now is the way on.
  const waiting = working?.phase === "ask_unreachable" || working?.phase === "spend_unreachable";
  if (busy) {
    return (
      <button type="button" className="grant-working" disabled>
        <span className="grant-ring" aria-hidden="true" />
        {working.verb === "grant_clear" ? "Giving…" : "Ending…"}
      </button>
    );
  }
  if (grant === undefined) {
    return (
      <Button variant="primary" size="sm" disabled={waiting} onClick={onGive}>
        Give the grant
      </Button>
    );
  }
  return (
    <Button variant="danger" size="sm" disabled={waiting} onClick={onEnd}>
      End the grant
    </Button>
  );
}

export function GrantLine(props: { project: { id: string; name: string } }) {
  const { project } = props;
  const { grants } = useGrants();
  const acts: GrantActs = useGrantAct();
  const { os } = useConnection();
  const serverName = useServerName();
  const [open, setOpen] = useState(false);
  const [dialog, setDialog] = useState(false);
  const bodyId = useId();
  const grant = grants[project.id];
  const line = acts.lines[project.id];
  const from = grant === undefined ? null : grantedFrom(grant.granted_by);

  const runGive = () => {
    setDialog(false);
    acts.press(project, "grant_clear");
  };

  return (
    <div
      className="grant-line"
      data-grant={grant === undefined ? "off" : "on"}
      // 13h: while the press waits for the server, the line keeps its row at full strength (`shell.css`).
      data-press={line?.phase === "ask_unreachable" || line?.phase === "spend_unreachable" ? "down" : undefined}
    >
      <div className="grant-row">
        <span className="grant-avatar" title="Orchestrator">
          <Avatar agent={agentLook("orchestrator")} size={20} />
        </span>
        <span className="grant-title">Orchestrator grant</span>
        <span className="grant-status">
          {grant === undefined ? (
            <span className="grant-state-off">
              <span className="grant-dot grant-dot-off" aria-hidden="true" />
              Off
            </span>
          ) : (
            <span className="grant-state-on">
              <span className="grant-dot grant-dot-on" aria-hidden="true" />
              On since <span className="grant-time">{clock(Date.parse(grant.granted_at))}</span>
              <span className="grant-from">{`· given from ${from}`}</span>
            </span>
          )}
        </span>
        <span className="grant-spacer" />
        <button
          type="button"
          className="grant-allows"
          aria-expanded={open}
          aria-controls={bodyId}
          title={open ? "Hide what it allows" : "Show what it allows"}
          onClick={() => setOpen((o) => !o)}
        >
          What it allows
          <Icon name={open ? "chevron-down" : "chevron-right"} size={14} />
        </button>
        <GrantControl
          grant={grant}
          working={line}
          onGive={() => setDialog(true)}
          onEnd={() => acts.press(project, "grant_revoke")}
        />
      </div>
      {line !== undefined ? (
        <GrantPressState line={line} serverName={serverName} onRetry={() => acts.retry(project.id)} />
      ) : null}
      {open ? (
        <div className="grant-open" id={bodyId}>
          <span className="grant-open-text">{GRANT_ALLOWS}</span>
          <BoundBox projectId={project.id} values />
          {os !== null && os !== "linux" ? (
            // 13h: a box with the ↻ icon, between the bound and the closing line, as the not-connected state draws it.
            <div className="grant-state grant-state-down grant-open-os" data-testid="grant-open-os">
              <span className="grant-state-icon">
                <Icon name="refresh" size={14} />
              </span>
              <span className="grant-state-text">
                {`This server runs ${osName(os)}. You can give the grant, but the Orchestrator settles nothing here yet.`}
              </span>
            </div>
          ) : null}
          <span className="grant-open-note">
            A halted run takes no act of the Orchestrator. Giving or ending the grant asks this Mac for a confirm code, as an
            answer does.
          </span>
        </div>
      ) : null}
      {dialog ? (
        <GrantDialog projectId={project.id} projectName={project.name} onGive={runGive} onCancel={() => setDialog(false)} />
      ) : null}
    </div>
  );
}
