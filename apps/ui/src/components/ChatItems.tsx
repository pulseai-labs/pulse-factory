// The message stream of a chat (11a): a day divider before the first item of each day, the operator's
// bubble with its time below, and the agent's turns. A turn has a header (the avatar, the agent, the time),
// one "Worked for" disclosure that folds its tool calls, its replies as Markdown, and its cards. Every item
// stays one `article` with its label and its `seq` in `data-seq`. Replies are set as React elements
// (`markdown.tsx`), never as HTML. The answer items (and a start card's result) render inside their cards.
import type { ChatItemBody, ChatItemRecord, QuestionRecord, RequestSummary, ToolTextRecord } from "@pulse-factory/api-client";
import { useEffect, useRef, useState } from "react";
import { lowerWords, actWords } from "../needs-you/actWords";
import { Column } from "../shell/Column";
import { useConnection } from "../state/connection";
import { useRequests } from "../state/requests";
import { Avatar, Chip, Icon, agentLook } from "../ui";
import { durationText, timeText } from "./chat-format";
import { ApprovalCard, QuestionCard, type AnswerFn } from "./Cards";
import { Markdown } from "./markdown";
import { StartCard } from "./StartCard";
import { ToolText } from "./ToolText";
import { dayKey, dayLabel, firstOf, groupTurns, type Block } from "./turns";
import { parseWake, wakeRequests, wakeSentence } from "./wake-block";
import "../styles/grant.css";

type Body<K extends ChatItemBody["kind"]> = Extract<ChatItemBody, { kind: K }>;

function Entry(props: { label: string; kind: string; seq: number; children: React.ReactNode }) {
  return (
    <article className={`entry entry-${props.kind}`} aria-label={props.label} data-seq={props.seq}>
      {props.children}
    </article>
  );
}

/** The one-line target of a tool call: the first of the usual fields of its input, else its first line. */
export function toolTarget(input: ToolTextRecord | null): string {
  if (input === null) return "";
  const text = input.text.trim();
  try {
    const parsed: unknown = JSON.parse(text);
    if (typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)) {
      const fields = parsed as Record<string, unknown>;
      for (const key of ["command", "file_path", "path", "pattern", "url", "query", "description"]) {
        const value = fields[key];
        if (typeof value === "string" && value !== "") return value.split("\n")[0] ?? "";
      }
      const first = Object.values(fields).find((v) => typeof v === "string" && v !== "");
      if (typeof first === "string") return first.split("\n")[0] ?? "";
      return "";
    }
  } catch {
    // Not JSON: the text itself is the target.
  }
  return text.split("\n")[0] ?? "";
}

function ToolRow(props: { seq: number | null; tool: string; input: ToolTextRecord | null; output: ToolTextRecord | null; isError: boolean; running: boolean }) {
  const { seq, tool, input, output, isError, running } = props;
  const target = toolTarget(input);
  return (
    <article className="tool-row" aria-label="Tool call" data-seq={seq ?? undefined}>
      <div className="tool-line">
        <span className="tool-name">{tool}</span>
        {target === "" ? null : <span className="tool-target">{target}</span>}
        {running ? <Chip>running</Chip> : null}
        {isError ? <Chip tone="red">error</Chip> : null}
      </div>
      {input === null && output === null ? null : (
        <details className="tool-more">
          <summary>Details</summary>
          <ToolText label="Input" value={input} />
          <ToolText label="Output" value={output} />
        </details>
      )}
    </article>
  );
}

function DayDivider(props: { label: string }) {
  return (
    <div className="day-divider">
      <span className="rule" />
      {props.label}
      <span className="rule" />
    </div>
  );
}

/** A centred system line: the idle release, and every other notice, in the same form. */
function NoticeLine(props: { item: ChatItemRecord; body: Body<"notice"> }) {
  const { item, body } = props;
  const text =
    body.code === "idle_release"
      ? `Session released after 30 idle minutes · ${timeText(item.created_at)} · the next message resumes it`
      : body.text;
  return (
    <Entry label="Notice" kind="notice" seq={item.seq}>
      <span className="rule" />
      <span className="notice-pill">
        <Icon name="clock" size={12} />
        {text}
      </span>
      <span className="rule" />
    </Entry>
  );
}

/**
 * The controller's wake block (13g): the notice item a halt below the line made when it started a turn of this
 * chat. It is the controller's text, not the operator's: the violet dashed box says so. One sentence for each
 * request line that parses, and any other line as its own text. Every text is a text node.
 */
function WakeBlock(props: { item: ChatItemRecord; body: Body<"notice">; projectName: string }) {
  const { item, body, projectName } = props;
  return (
    <article className="entry entry-wake wake-block" aria-label="Notice from the controller" data-seq={item.seq}>
      <div className="wake-head">
        <span className="wake-icon">
          <Icon name="zap" size={14} />
        </span>
        <span className="wake-title">Notice from the controller</span>
        <Chip mono>wake</Chip>
        <span className="wake-spacer" />
        <span className="wake-time">{`${timeText(item.created_at)} · not sent by you`}</span>
      </div>
      {parseWake(body.text).map((entry, i) => (
        <span key={i} className="wake-line" data-testid="wake-line">
          {entry.kind === "request" ? wakeSentence(entry.summary, entry.request, projectName) : entry.text}
        </span>
      ))}
    </article>
  );
}

/** A request this session settled in the turn a wake started (13g): the act in plain words and the side it was on. */
function ChatSettledRow(props: { request: RequestSummary }) {
  const { request } = props;
  const settled = request.settled;
  if (settled === undefined) return null;
  const act = actWords(settled, request.cause);
  const above = request.line === "above";
  return (
    <li className="wake-settled" aria-label={`Settled ${request.id}`}>
      <span className="wake-settled-icon">
        <Icon name={act.icon} size={14} />
      </span>
      <span>{`Settled ${request.id}: ${lowerWords(act)}`}</span>
      <span className="wake-spacer" />
      <span className={`grant-pill ${above ? "grant-pill-amber" : "grant-pill-violet"}`}>
        <span className="grant-pill-dot" aria-hidden="true" />
        {above ? "Above the line" : "Below the line"}
      </span>
    </li>
  );
}

interface Shared {
  items: ChatItemRecord[];
  bySeq: Map<number, ChatItemRecord>;
  answers: Map<number, ChatItemRecord>;
  running: Record<string, string>;
  readOnly: boolean;
  onAnswer: AnswerFn;
  /** The project's name, for the sentences of a wake block. */
  projectName: string;
}

/** One item that is not a tool call or a turn result, as its article or card. */
function ItemView(props: { item: ChatItemRecord } & Shared) {
  const { item, bySeq, answers, readOnly, onAnswer, projectName } = props;
  const body = item.body;
  switch (body.kind) {
    case "operator_message":
      return (
        <Entry label="Operator message" kind="operator" seq={item.seq}>
          <p className="bubble">{body.text}</p>
          <time className="entry-time">{timeText(item.created_at)}</time>
        </Entry>
      );
    case "assistant_text":
      return (
        <Entry label="Reply" kind="reply" seq={item.seq}>
          <Markdown text={body.text} />
        </Entry>
      );
    case "approval_request":
      return (
        <ApprovalCard
          request={item}
          body={body}
          answer={answers.get(item.seq) ?? null}
          readOnly={readOnly}
          onAnswer={onAnswer}
        />
      );
    case "question_request":
      return (
        <QuestionCard
          request={item}
          requestId={body.request_id}
          questions={body.items as QuestionRecord[]}
          answer={answers.get(item.seq) ?? null}
          readOnly={readOnly}
          onAnswer={onAnswer}
        />
      );
    case "approval_answer":
    case "question_answer":
      // Inside its card. An answer whose request this app does not hold has no card to go in.
      if (item.answers_seq !== null && bySeq.has(item.answers_seq)) return null;
      return (
        <Entry label="Answer" kind="notice" seq={item.seq}>
          <p className="entry-text">{`An answer to a request this app has not seen (${body.outcome})`}</p>
        </Entry>
      );
    case "start_card": {
      const answer = answers.get(item.seq);
      return (
        <StartCard
          seq={item.seq}
          card={body}
          proposedAt={item.created_at}
          result={answer && answer.body.kind === "start_result" ? answer.body : null}
          resultAt={answer && answer.body.kind === "start_result" ? answer.created_at : null}
          readOnly={readOnly}
        />
      );
    }
    case "start_result": {
      // Inside its card. A result whose card this app does not hold has no card to go in.
      const card = item.answers_seq === null ? undefined : bySeq.get(item.answers_seq);
      if (card && card.body.kind === "start_card") return null;
      return (
        <Entry label="Answer" kind="notice" seq={item.seq}>
          <p className="entry-text">{`An answer to a start card this app has not seen (${body.result})`}</p>
        </Entry>
      );
    }
    case "background_task":
      return (
        <Entry label="Background task" kind="task" seq={item.seq}>
          <p className="entry-text">
            {`Background task ${body.event === "finished" ? "finished" : "started"}: ${body.description ?? body.task_id}${body.summary ? ` (${body.summary})` : ""}`}
          </p>
        </Entry>
      );
    case "notice":
      return body.code === "wake" ? <WakeBlock item={item} body={body} projectName={projectName} /> : <NoticeLine item={item} body={body} />;
    case "redacted":
      return (
        <Entry label="Redacted item" kind="notice" seq={item.seq}>
          <p className="entry-text muted">{`Redacted ${body.item_kind}`}</p>
        </Entry>
      );
    case "unknown":
      return (
        <Entry label="Unsupported item" kind="notice" seq={item.seq}>
          <p className="entry-text muted">{`An item this app cannot show (${body.item_kind})`}</p>
        </Entry>
      );
    case "tool_call":
    case "turn_result":
      return null;
  }
}

/** What a turn that ended says besides its duration: the failure, or the stop (with 11b's stop icon, KL-3). */
function endLine(result: Body<"turn_result">, at: string): string | null {
  if (result.stop === "interrupted") return `You stopped the turn · ${timeText(at)}. The session stays open.`;
  if (result.is_error) return `The turn failed: ${result.stop}`;
  return null;
}

/**
 * The "Worked for" disclosure: the turn's tool calls, folded. It is open while the turn runs and closed
 * once the turn has ended; the operator's own toggle wins after that. It is the `Turn result` article
 * of its turn once the result is held, and it has no label before.
 */
function Disclosure(props: {
  calls: ChatItemRecord[];
  lone: Array<[string, string]>;
  running: Record<string, string>;
  result: ChatItemRecord | null;
}) {
  const { calls, lone, running, result } = props;
  const [chosen, setChosen] = useState<boolean | null>(null);
  const ended = result !== null;
  const open = chosen ?? !ended;
  const resultBody = result?.body.kind === "turn_result" ? result.body : null;
  const label = resultBody ? `Worked for ${durationText(resultBody.duration_ms)}` : "Working…";
  return (
    <article
      className="work"
      aria-label={ended ? "Turn result" : undefined}
      data-seq={result?.seq}
    >
      <button type="button" className="work-toggle" aria-expanded={open} onClick={() => setChosen(!open)}>
        {label}
        <Icon name={open ? "chevron-down" : "chevron-right"} size={14} />
      </button>
      {open ? (
        <div className="work-rows">
          {calls.map((it) => {
            const body = it.body as Body<"tool_call">;
            return (
              <ToolRow
                key={it.seq}
                seq={it.seq}
                tool={body.tool}
                input={body.input}
                output={body.output}
                isError={body.is_error}
                running={!body.finished && body.call_id in running}
              />
            );
          })}
          {lone.map(([callId, tool]) => (
            <ToolRow key={`running-${callId}`} seq={null} tool={tool} input={null} output={null} isError={false} running />
          ))}
        </div>
      ) : null}
    </article>
  );
}

function Turn(props: {
  block: Extract<Block, { type: "turn" }>;
  lone: Array<[string, string]>;
  delta: string;
  agentId: string;
  agentName: string;
  /** The requests this session settled that the wake before this turn listed. */
  settled: RequestSummary[];
} & Shared) {
  const { block, lone, delta, agentId, agentName, settled, ...shared } = props;
  const { result } = block;
  const resultBody = result?.body.kind === "turn_result" ? result.body : null;
  const calls = block.items.filter((i) => i.body.kind === "tool_call");
  const hasWork = calls.length > 0 || lone.length > 0;
  const first = block.items[0] ?? result;
  // The disclosure takes the place of the turn's first tool call; every other item keeps its `seq` order.
  const firstCall = calls[0];
  const end = resultBody && result ? endLine(resultBody, result.created_at) : null;

  return (
    <div className="turn">
      <div className="turn-head">
        <Avatar agent={agentLook(agentId)} size={20} />
        <span className="turn-agent">{agentName}</span>
        {first ? <time className="entry-time">{timeText(first.created_at)}</time> : null}
      </div>
      {block.items.map((it) => {
        if (it.body.kind === "tool_call") {
          return it === firstCall ? (
            <Disclosure key={`work-${it.seq}`} calls={calls} lone={lone} running={shared.running} result={result} />
          ) : null;
        }
        return <ItemView key={it.seq} item={it} {...shared} />;
      })}
      {calls.length === 0 && lone.length > 0 ? (
        <Disclosure key="work-lone" calls={[]} lone={lone} running={shared.running} result={result} />
      ) : null}
      {delta === "" ? null : (
        <article className="entry entry-reply" aria-label="Reply in progress">
          <p className="entry-text">{delta}</p>
        </article>
      )}
      {settled.length === 0 ? null : (
        <ul className="wake-settled-list" aria-label="Settled by this turn">
          {settled.map((r) => (
            <ChatSettledRow key={r.id} request={r} />
          ))}
        </ul>
      )}
      {result && resultBody ? (
        hasWork ? (
          end ? (
            <p className="turn-end">
              {resultBody.stop === "interrupted" ? <Icon name="square" size={11} /> : null}
              {end}
            </p>
          ) : null
        ) : (
          <Entry label="Turn result" kind="result" seq={result.seq}>
            <p className="turn-end">
              {end !== null && resultBody.stop === "interrupted" ? <Icon name="square" size={11} /> : null}
              {end ?? `Worked for ${durationText(resultBody.duration_ms)}`}
            </p>
          </Entry>
        )
      ) : null}
    </div>
  );
}

/** The requests a `wake` item lists, in its order; none for any other item. */
function listedBy(it: ChatItemRecord): string[] {
  return it.body.kind === "notice" && it.body.code === "wake" ? wakeRequests(parseWake(it.body.text)) : [];
}

/** The request a notice of a request names (`request_opened`, `request_revised`, `request_closed`): the ID of the
 * closing `Read it: pulse-factory show <R-n>` the controller writes (`notice_line`). `null` for any other item. */
export function noticeRequest(it: ChatItemRecord): string | null {
  if (it.body.kind !== "notice" || !it.body.code.startsWith("request_")) return null;
  return /pulse-factory show (R-\d+)\s*$/.exec(it.body.text)?.[1] ?? null;
}

/**
 * The items the chat draws (13g; gap 7 of the r2.s3 gap walk). An opened or revised notice of a request is left out when it
 * comes before a wake block of this chat that lists the request: the block carries it. A revised notice after that block
 * stays, since the block shows the older text and the settle path refuses a revised request as moved. A closed notice of a
 * listed request is left out only when `settledHere` says this session settled it, since the settled row under the reply
 * then says how it ended; a request the operator or another session closed keeps its closed line. A notice of any other
 * request stays, as its own line.
 */
export function drawnItems(items: ChatItemRecord[], settledHere: (request: string) => boolean): ChatItemRecord[] {
  // The last wake block that lists each request, by seq.
  const lastListed = new Map<string, number>();
  for (const it of items) for (const id of listedBy(it)) lastListed.set(id, Math.max(lastListed.get(id) ?? it.seq, it.seq));
  if (lastListed.size === 0) return items;
  return items.filter((it) => {
    const request = noticeRequest(it);
    const listedAt = request === null ? undefined : lastListed.get(request);
    if (request === null || listedAt === undefined || it.body.kind !== "notice") return true;
    if (it.body.code === "request_closed") return !settledHere(request);
    if (it.body.code === "request_opened" || it.body.code === "request_revised") return it.seq > listedAt;
    return true;
  });
}

/**
 * Reads `requests` (all of them) when a wake block of the chat lists a request that the requests state does not hold. The
 * stream's `requests` frame lists only the open requests, so a request closed before this launch reaches the state only
 * through a read; Needs you reads it when it opens. Without this, a chat opened first drew the closed line of a request
 * its session settled and no settled row (gap 7 and N3 of PR #98's Mac walk). A request is asked for once per open chat:
 * one that the read does not return (for example one the server no longer holds) is not asked for again, and a read that
 * fails is not repeated.
 */
function useWokenRequests(items: ChatItemRecord[], byId: Record<string, RequestSummary>): void {
  const { call } = useConnection();
  const { apply } = useRequests();
  const asked = useRef(new Set<string>());
  // Only an unmount drops a read's answer. The `key` below goes empty on the render after a read starts (its IDs are now
  // asked), so a cleanup tied to `key` would throw away every answer that a frame or a delta re-rendered the chat before.
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const missing = [...new Set(items.flatMap(listedBy))].filter((id) => byId[id] === undefined && !asked.current.has(id));
  const key = missing.join(",");
  useEffect(() => {
    if (key === "") return;
    for (const id of key.split(",")) asked.current.add(id);
    void (async () => {
      try {
        const list = await call((t) => t.requests({ all: true }));
        if (mounted.current) apply({ type: "read", list });
      } catch {
        // A disconnect shows the 3c banner; the chat keeps the lines it has.
      }
    })();
  }, [key, call, apply]);
}

/**
 * The requests that this session settled and that the wake before a turn (or a wake inside it) lists: one row each under its reply.
 * A request another session settled, a request not settled, and one that the requests state does not hold have no row.
 */
function settledBy(
  block: Extract<Block, { type: "turn" }>,
  before: Block | undefined,
  byId: Record<string, RequestSummary>,
  sessionId: string,
): RequestSummary[] {
  const ids = [...(before?.type === "item" ? listedBy(before.item) : []), ...block.items.flatMap(listedBy)];
  return [...new Set(ids)]
    .map((id) => byId[id])
    .filter((r): r is RequestSummary => r !== undefined && r.settled?.session === sessionId);
}

export function Messages(props: {
  items: ChatItemRecord[];
  delta: string;
  /** `tool_running` calls with no finished item: call ID to tool. */
  running: Record<string, string>;
  /** Cards and the composer cannot change anything: the session ended. */
  readOnly: boolean;
  onAnswer: AnswerFn;
  agentId: string;
  agentName: string;
  /** The session's state is `working`: a line under the last item says so. */
  working: boolean;
  /** The session's ID and its project's name: the settled rows and the sentences of a wake block. */
  sessionId: string;
  projectName: string;
}) {
  const { items: all, delta, running, readOnly, onAnswer, agentId, agentName, working, sessionId, projectName } = props;
  const { state: requestsState } = useRequests();
  useWokenRequests(all, requestsState.byId);
  const items = drawnItems(all, (id) => requestsState.byId[id]?.settled?.session === sessionId);
  const bySeq = new Map(items.map((i) => [i.seq, i]));
  const answers = new Map<number, ChatItemRecord>();
  for (const it of items) {
    if (
      it.answers_seq !== null &&
      (it.body.kind === "approval_answer" || it.body.kind === "question_answer" || it.body.kind === "start_result")
    ) {
      answers.set(it.answers_seq, it);
    }
  }
  const heldCalls = new Set<string>();
  for (const it of items) if (it.body.kind === "tool_call") heldCalls.add(it.body.call_id);
  const lone = Object.entries(running).filter(([callId]) => !heldCalls.has(callId));

  // The running calls and the delta text belong to the turn that runs: the last turn when it has no result,
  // else a turn that has not made an item yet.
  const blocks = groupTurns(items);
  const last = blocks.at(-1);
  const hasOpenTurn = last !== undefined && last.type === "turn" && last.result === null;
  if (!hasOpenTurn && (lone.length > 0 || delta !== "")) blocks.push({ type: "turn", items: [], result: null });
  const openIndex = blocks.length - 1;

  const nowMs = Date.now();
  let previousDay: string | null = null;
  const shared: Shared = { items, bySeq, answers, running, readOnly, onAnswer, projectName };

  return (
    <div className="messages" role="log" aria-label="Messages">
      <Column max={736}>
        {blocks.map((block, index) => {
          const head = firstOf(block);
          const day = head ? dayKey(head.created_at) : null;
          const divider = day !== null && day !== previousDay ? <DayDivider key={`day-${day}`} label={dayLabel(day, nowMs)} /> : null;
          if (day !== null) previousDay = day;
          const key = head ? head.seq : `open-${index}`;
          // The turn that follows a `wake` item, or holds one: the requests that block lists and this session settled.
          const settled = block.type === "turn" ? settledBy(block, blocks[index - 1], requestsState.byId, sessionId) : [];
          const view =
            block.type === "item" ? (
              <ItemView key={key} item={block.item} {...shared} />
            ) : (
              <Turn
                key={key}
                block={block}
                lone={index === openIndex && block.result === null ? lone : []}
                delta={index === openIndex && block.result === null ? delta : ""}
                agentId={agentId}
                agentName={agentName}
                settled={settled}
                {...shared}
              />
            );
          return divider ? [divider, view] : view;
        })}
        {working ? (
          <div className="working-line" role="status">
            <span className="working-dot" />
            {`${agentName} is working`}
          </div>
        ) : null}
      </Column>
    </div>
  );
}
