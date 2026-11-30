// The start card (11c): a proposal that the Orchestrator chat posted, with the facts of the plan, and one
// button. **Start workflow** is one press (G1): it asks the server for a one-use code for this proposal and
// this plan, and at once arms the run with it. The code lives in this component's state only: it is never
// shown, stored, logged or put in a URL. The card learns the outcome from the `start_result` item on the
// chat stream the shell already holds, so it has no timer and no stream of its own.
//
// r1.s6.w2: the head has 11c's chip row (the spine ID, the spine branch, an arrow, the base: KL-4) and the
// merge sentence as 11c writes it (P5); the limits are three icon tiles, and the seeds, relaunch and loops are
// the group's title; the item count is at the right of the Work items label row; after the start the card
// ends in the Started block, with the quiet "Open run view" link, and the note and the two stubs leave.
//
// r2.s3.w5 (13e): a card whose project holds no live grant offers the toggle "Also give the Orchestrator the
// grant for <project>", off by default. With it on, the one press arms the run as before and then, after the
// admitted arm, gives the grant with the press of `state/grants.tsx` (its own code and command ID). A grant that
// fails leaves the run started: its state line shows under the card's foot, with Try again for the grant alone.
import type { ArmMerge, ChatItemBody } from "@pulse-factory/api-client";
import { Fragment, useId, useState } from "react";
import { asTransportError, useConnection, useServerName } from "../state/connection";
import { useGrantAct, useGrants } from "../state/grants";
import { Avatar, Button, Chip, Eyebrow, Icon, NotBuilt, agentLook, modelName, type IconName } from "../ui";
import "../styles/grant.css";
import { BoundParagraph } from "./BoundBox";
import { timeText } from "./chat-format";
import { useCommandId } from "./command-id";
import { clock } from "./format";
import { GrantPressState, grantedFrom } from "./GrantLine";

type Card = Extract<ChatItemBody, { kind: "start_card" }>;

/** The toggle's grey text (13e), before and after the bound's sentences. */
const GRANT_BEFORE = "It may then settle this run’s halts below the line, inside its launch count.";
const GRANT_AFTER = "Start workflow gives it with the same press.";
type Result = Extract<ChatItemBody, { kind: "start_result" }>;

/** One tile of the Limits group: 11c's icon tile, the value, and the label. */
function Tile(props: { value: string | number; label: string; icon: IconName; tone: "blue" | "violet" | "neutral"; name?: string }) {
  return (
    <div className="limit-tile" {...(props.name ? { role: "group", "aria-label": props.name } : {})}>
      <span className={`limit-icon limit-icon-${props.tone}`}>
        <Icon name={props.icon} size={14} />
      </span>
      <span className="limit-text">
        <span className="limit-value">{props.value}</span>
        <span className="limit-label">{props.label}</span>
      </span>
    </div>
  );
}

/**
 * One merge as 11c writes it (ruling P5), with the base in a code chip. The merge rule is not a field of
 * `ArmMerge`: the server writes it into `sentence`, in one of two forms only (`arm.rs:315-322`):
 * "item PRs merge into <base> on green checks with no ack" reads "Item PRs merge into `<base>` without
 * asking.", and "the <track> PR merges into <base> only on the claim's ack" reads "The <track> PR into
 * `<base>` waits for you." Any other sentence shows unchanged, as the server wrote it. The base and the track
 * are the merge's own fields.
 */
function MergeSentence(props: { merge: ArmMerge }) {
  const { sentence, base, track } = props.merge;
  if (sentence.startsWith("item PRs merge into ")) {
    return (
      <span>
        Item PRs merge into <code className="merge-code">{base}</code> without asking.
      </span>
    );
  }
  if (sentence.endsWith(" only on the claim's ack")) {
    return (
      <span>
        {`The ${track} PR into `}
        <code className="merge-code">{base}</code> waits for you.
      </span>
    );
  }
  return <span>{sentence}</span>;
}

function Section(props: { name: string; aside?: string; children?: React.ReactNode }) {
  return (
    <div className="card-section" role="group" aria-label={props.name}>
      <div className="section-head">
        <span className="section-title">{props.name}</span>
        {props.aside ? <span className="section-aside">{props.aside}</span> : null}
      </div>
      {props.children}
    </div>
  );
}

export function StartCard(props: {
  seq: number;
  card: Card;
  /** When the proposal was posted (the card item's `created_at`). */
  proposedAt: string;
  result: Result | null;
  /** When the result was posted (the `start_result` item's `created_at`). */
  resultAt: string | null;
  readOnly: boolean;
}) {
  const { seq, card, proposedAt, result, resultAt, readOnly } = props;
  const { call, server } = useConnection();
  const confirmId = useCommandId();
  const armId = useCommandId();
  // The code of the press that is under way. It is kept after `unreachable` on `arm`, for the next press.
  const [code, setCode] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // The arm went through: the card now waits for its `start_result` item.
  const [sent, setSent] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // The grant: offered while the server says the project holds none; the choice is the operator's, off by default.
  const { grants, loaded: grantsLoaded } = useGrants();
  const acts = useGrantAct();
  const serverName = useServerName();
  const [giveGrant, setGiveGrant] = useState(false);
  const labelId = useId();
  const project = { id: card.project_id, name: card.project_name };
  const offered = !readOnly && result === null && !sent && grantsLoaded && grants[card.project_id] === undefined;
  const s = card.summary;

  async function start() {
    if (busy || sent) return;
    setBusy(true);
    setProblem(null);
    let held = code;
    let stage: "confirm" | "arm" = "confirm";
    try {
      if (held === null) {
        const id = confirmId.idFor("confirm");
        const out = await call((t) =>
          t.confirmCode({ subject: { kind: "arm", proposal: card.proposal, plan_sha256: card.plan_sha256 }, command_id: id }),
        );
        confirmId.clear();
        if (out.code === null) {
          // A replay of an answer this app never received: the server cannot show the code again.
          setProblem("The code was issued before, and the server cannot show it again. Press Start workflow again for a new one.");
          return;
        }
        held = out.code;
        setCode(held);
      }
      stage = "arm";
      const spent = held;
      const id = armId.idFor(`arm:${spent}`);
      await call((t) => t.arm({ proposal: card.proposal, plan_sha256: card.plan_sha256, code: spent, command_id: id }));
      armId.clear();
      setCode(null);
      setSent(true);
      // The run is armed: the grant is a second press, with its own code, and its failure never undoes the arm.
      if (offered && giveGrant) acts.press(project, "grant_clear");
    } catch (e) {
      const err = asTransportError(e);
      if (stage === "confirm") {
        if (err.kind !== "unreachable") confirmId.clear();
      } else if (err.kind !== "unreachable") {
        // Any refusal spends or kills the code: the next press asks for a new one.
        armId.clear();
        setCode(null);
      }
      // After `unreachable` on `arm`, the code and the command ID stay: the next press retries `arm` with them.
      setProblem(err.message);
    } finally {
      setBusy(false);
    }
  }

  // The spine's branch (KL-4): the base of the first merge whose base is not the default branch. With no such
  // merge the row shows the spine ID only. The base the row ends in is the plan's default branch.
  const spineBranch = s.merges.find((m) => m.base !== s.default_branch)?.base ?? null;

  // The seeds, the relaunch limit and the loops: the Limits group's title (d24-1, d24-4).
  const others = [
    ...s.caps.seeds.map((x) => `seed ${x.id}: at most ${x.max}`),
    `relaunch: ${s.caps.relaunch}`,
    ...s.caps.loops.map((x) => `loop ${x.track} ${x.from} to ${x.to}: at most ${x.max}`),
  ].join(" · ");

  // The run is armed: the card ends in the Started block, and the note and the two stubs leave (W1-31).
  const armed = result !== null && result.result === "armed" ? result : null;
  const device = result?.device ? (result.device === server.device.id ? server.device.name : result.device) : "";
  const at = resultAt === null ? "" : timeText(resultAt);
  // The grant this card gave (the answer of its press), and the state of a press that has not ended well.
  const given = acts.done[card.project_id];
  const grantLine = sent ? acts.lines[card.project_id] : undefined;
  const grantState =
    grantLine === undefined ? null : grantLine.phase === "asking" || grantLine.phase === "spending" ? (
      <p className="start-grant-wait" role="status">
        Giving the grant…
      </p>
    ) : (
      <div className="start-grant-state">
        <GrantPressState line={grantLine} serverName={serverName} onRetry={() => acts.retry(card.project_id)} />
      </div>
    );

  return (
    <article className="entry start-card" aria-label="Start workflow" data-testid="start-card" data-proposal={card.proposal} data-seq={seq}>
      <div className="start-head">
        <div className="start-eyebrow">
          <Icon name="activity" size={14} />
          <Eyebrow>Start a workflow</Eyebrow>
          <span className="start-proposed">{`proposed ${timeText(proposedAt)}`}</span>
        </div>
        <div className="start-title">
          <span className="start-project">{card.project_name}</span>
          {s.paper ? (
            <Chip tone="mint" role="group" aria-label="Paper env" title="No model, no spend">
              Paper
            </Chip>
          ) : null}
        </div>

        <div className="start-branches" role="group" aria-label="Spine and branches">
          <Chip mono>{s.spine}</Chip>
          {spineBranch === null ? null : (
            <>
              <Chip mono tone="violet">
                {spineBranch}
              </Chip>
              <span className="branch-arrow">
                <Icon name="chevron-right" size={14} />
              </span>
              <Chip mono tone="mint">
                {s.default_branch}
              </Chip>
            </>
          )}
        </div>

        <div className="limits" role="group" aria-label="Limits" title={others}>
          <div className="limit-tiles">
            <Tile value={s.caps.model_sessions} label="Model sessions" icon="sparkles" tone="violet" />
            <Tile value={s.caps.cold_builds} label="Cold builds" icon="zap" tone="blue" />
            {s.most_launches === null ? null : (
              <Tile value={s.most_launches} label="Most sessions" icon="layers" tone="neutral" name="Most sessions" />
            )}
          </div>
          <p className="limit-note">The run stops and asks you when it reaches a limit.</p>
        </div>
        {s.merges.length === 0 ? null : (
          <div className="merge-line" role="group" aria-label="Merge line">
            <Icon name="git-branch" size={14} />
            <span>
              {s.merges.map((m, i) => (
                <Fragment key={i}>
                  {i === 0 ? null : " "}
                  <MergeSentence merge={m} />
                </Fragment>
              ))}
            </span>
          </div>
        )}
      </div>

      {s.items === null ? null : <Section name="Work items" aside={`${s.items} work ${s.items === 1 ? "item" : "items"}`} />}

      <Section name="Who runs it">
        <ul className="role-list">
          {s.roles.map((r) => (
            <li key={r.name} className="role-row">
              <span className="role-name">{r.name}</span>
              <span className="role-model">{modelName(r.model)}</span>
              <Chip mono>{r.runtime}</Chip>
            </li>
          ))}
        </ul>
      </Section>

      {offered ? (
        <div className="start-grant" role="group" aria-label="Grant for this run">
          <button
            type="button"
            className="start-grant-toggle"
            role="checkbox"
            aria-checked={giveGrant}
            aria-labelledby={labelId}
            data-testid="start-grant-toggle"
            onClick={() => setGiveGrant((on) => !on)}
          >
            <span className={`start-grant-box${giveGrant ? " start-grant-box-on" : ""}`} aria-hidden="true">
              {giveGrant ? <Icon name="check" size={12} /> : null}
            </span>
            <span className="start-grant-avatar" aria-hidden="true">
              <Avatar agent={agentLook("orchestrator")} size={20} />
            </span>
            <span id={labelId}>{`Also give the Orchestrator the grant for ${card.project_name}`}</span>
          </button>
          {/* 13e: the bound is part of this grey text, read when the toggle turns on; no box, no label. */}
          {giveGrant ? (
            <BoundParagraph projectId={card.project_id} className="start-grant-text" before={GRANT_BEFORE} after={GRANT_AFTER} />
          ) : (
            <span className="start-grant-text">{`${GRANT_BEFORE} ${GRANT_AFTER}`}</span>
          )}
        </div>
      ) : null}

      {armed ? (
        <div
          className="start-started"
          role="status"
          data-testid="start-outcome"
          data-run={armed.run ?? ""}
          data-device={armed.device ?? ""}
        >
          <span className="started-icon">
            <Icon name="check" size={15} />
          </span>
          <span className="started-title">Started</span>
          <span className="started-meta">{`${device === "" ? "unknown device" : device} · ${at}`}</span>
          <span className="head-spacer" />
          <span className="started-run">
            Run <b>{armed.run ?? "unknown"}</b> is running
          </span>
          <NotBuilt as="button" label="Open run view" />
        </div>
      ) : (
        <div className="start-foot">
          {/* 13e: the note sits at the left of the buttons' row. */}
          <div className="start-foot-row">
            <p className="start-note">Nothing launches until you start it.</p>
            <div className="start-actions">
              <NotBuilt as="button" label="CLI" />
              <NotBuilt as="button" label="Change something" />
              {result !== null || readOnly ? null : (
                <Button variant="primary" size="lg" icon="play" data-testid="start-workflow" disabled={busy || sent} onClick={() => void start()}>
                  Start workflow
                </Button>
              )}
            </div>
          </div>
          {result !== null ? (
            <p className="start-outcome" role="status" data-testid="start-outcome">
              <strong>
                {result.result === "withdrawn"
                  ? `Withdrawn: ${result.reason ?? "the proposal was withdrawn"}`
                  : `Failed: ${result.reason ?? "the run could not start"}`}
              </strong>
            </p>
          ) : sent ? (
            <p className="start-outcome" role="status" data-testid="start-outcome">
              <strong>Arming…</strong>
            </p>
          ) : null}
          {problem ? (
            <p className="problem-title" role="alert">
              {problem}
            </p>
          ) : null}
        </div>
      )}
      {armed && given !== undefined ? (
        <div className="start-grant-given" data-testid="start-grant-given">
          <span className="start-grant-avatar" aria-hidden="true">
            <Avatar agent={agentLook("orchestrator")} size={20} />
          </span>
          <span className="start-grant-given-title">Grant given</span>
          <span className="start-grant-given-meta">{`${grantedFrom(given.grant.granted_by)} · ${clock(Date.parse(given.grant.granted_at))}`}</span>
          <span className="start-grant-given-project">{`· ${card.project_name}`}</span>
        </div>
      ) : null}
      {grantState}
    </article>
  );
}
