// The clear grant in the app (r2.s3.w5; frames 13d, 13h, 13i). `useGrants()` reads the live grants from the
// requests state, which the stream's `requests` and `grants` frames and a `requests` read feed. `useGrantAct()`
// is the press: one press is two calls in order, as an answer's is (`needs-you/useConfirmedAct.ts`):
// `confirmCode` with the `grant` subject and a fresh command ID, then `grantClear` or `grantRevoke` with that code
// and a second fresh command ID. The code lives in this hook's memory for that one press: never rendered, stored,
// logged or put in a URL. The press is keyed by project, and a press while one is in flight for the project starts
// nothing. The rules of the card's press carry over:
//   - `unreachable` on the ask shows the line and Retry now, which asks again with a new command ID;
//   - `unreachable` on the spend shows the line and Retry now, which spends the same code with the same ID;
//   - a refusal drops the code and shows "<server> refused it." with its line, and Try again, which asks a new
//     code; `subject_moved` reads `requests` once, drops the press and keeps the server's text, with no Try again;
//   - a down kind leaves the line to the 3c banner;
//   - success applies the answer at once (`granted`); a replay reads `requests` once and claims no outcome.
//
// Like the card's press, this is a freshness and binding check, not a check that a person is present.
import type { ClearGrant, ConfirmCodeArgs, GrantChanged, GrantVerb } from "@pulse-factory/api-client";
import { useCallback, useEffect, useRef, useState } from "react";
import { newCommandId } from "../components/command-id";
import { refusalLine } from "../components/ConfirmDialog";
import { asTransportError, isDownKind, useConnection } from "./connection";
import { useRequests } from "./requests";

/** The live grants, by project, and whether the server has told them yet. */
export function useGrants(): { grants: Record<string, ClearGrant>; loaded: boolean } {
  const { state } = useRequests();
  return { grants: state.grants, loaded: state.grantsLoaded };
}

/** The words of an expired code on the grant line (13h; call 14). */
export const CODE_EXPIRED_LINE = "Its confirm code had expired, so nothing changed. Press again to get a new one.";

/** What a project's line shows of its press: the working state, the not-connected lines, a refusal. */
export interface GrantPressLine {
  phase: "asking" | "ask_unreachable" | "spending" | "spend_unreachable" | "ended";
  verb: GrantVerb;
  /** The refusal's line, after the bold "<server> refused it." */
  message: string | null;
  /** A refusal that leaves the press to try again: the same act, a new code. */
  again: boolean;
}

/** The project a press is for: its ID for the subject and its name for the lines. */
export interface GrantProject {
  id: string;
  name: string;
}

interface Pending {
  project: GrantProject;
  verb: GrantVerb;
  /** In memory only. `null` until the ask answers. */
  code: string | null;
  /** The command ID of the spend: kept for a retry after `unreachable`, and only then. */
  spendId: string | null;
}

export interface GrantActs {
  /** The line of each project's press in flight or ended, by project ID. */
  lines: Record<string, GrantPressLine>;
  /** The answer of each press this hook finished, by project ID: what "Grant given" reads. */
  done: Record<string, GrantChanged>;
  /** Press: ask a code, then spend it at once. A press while another is in flight for this project does nothing. */
  press(project: GrantProject, verb: GrantVerb): void;
  /** Retry after `unreachable` (the ask again with a new ID, or the spend again with the same code and ID), or Try again after a refusal. */
  retry(projectId: string): void;
  /** Drops a project's line and press (for example when the page that showed it closes). */
  dismiss(projectId: string): void;
  /** A press is in flight for this project: its control is disabled and reads "Giving…" or "Ending…". */
  inFlight(projectId: string): boolean;
}

export function useGrantAct(): GrantActs {
  const { call } = useConnection();
  const { apply } = useRequests();
  const [lines, setLines] = useState<Record<string, GrantPressLine>>({});
  const [done, setDone] = useState<Record<string, GrantChanged>>({});
  const pending = useRef(new Map<string, Pending>());
  const busy = useRef(new Set<string>());
  const live = useRef(true);

  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  const setLine = useCallback((id: string, line: GrantPressLine | null) => {
    if (!live.current) return;
    setLines((all) => {
      if (line === null) {
        if (!(id in all)) return all;
        const rest = { ...all };
        delete rest[id];
        return rest;
      }
      return { ...all, [id]: line };
    });
  }, []);

  /** A read of `requests` (the grants come with it), for `subject_moved` and a replay. It applies to the shared state. */
  const readRequests = useCallback(async () => {
    try {
      const list = await call((t) => t.requests({ all: true }));
      apply({ type: "read", list });
    } catch {
      // A disconnect shows the 3c banner.
    }
  }, [call, apply]);

  const spend = useCallback(
    async (id: string) => {
      const p = pending.current.get(id);
      if (p === undefined || p.code === null) return;
      const { code, verb } = p;
      busy.current.add(id);
      setLine(id, { phase: "spending", verb, message: null, again: false });
      const commandId = (p.spendId ??= newCommandId());
      const args = { project_id: p.project.id, code, command_id: commandId };
      try {
        const changed = await call((t) => (verb === "grant_clear" ? t.grantClear(args) : t.grantRevoke(args)));
        // The act landed: its answer applies even if the line or the page is gone meanwhile.
        pending.current.delete(id);
        busy.current.delete(id);
        setLine(id, null);
        if (changed.replayed) {
          void readRequests();
        } else {
          apply({ type: "granted", changed });
          if (live.current) setDone((d) => ({ ...d, [id]: changed }));
        }
      } catch (e) {
        busy.current.delete(id);
        const err = asTransportError(e);
        if (err.kind === "unreachable") {
          setLine(id, { phase: "spend_unreachable", verb, message: null, again: false });
          return;
        }
        // The code is spent or refused: drop it. The press stays for Try again unless the grant moved.
        p.code = null;
        p.spendId = null;
        if (isDownKind(err.kind)) {
          pending.current.delete(id);
          setLine(id, null);
          return;
        }
        const moved = err.refusal === "subject_moved";
        if (moved) {
          pending.current.delete(id);
          void readRequests();
        }
        const message = err.refusal === "code_expired" ? CODE_EXPIRED_LINE : moved ? err.message : refusalLine(err);
        setLine(id, { phase: "ended", verb, message, again: !moved });
      }
    },
    [call, apply, readRequests, setLine],
  );

  const ask = useCallback(
    async (id: string) => {
      const p = pending.current.get(id);
      if (p === undefined) return;
      const { verb } = p;
      busy.current.add(id);
      p.code = null;
      p.spendId = null;
      setLine(id, { phase: "asking", verb, message: null, again: false });
      try {
        // A fresh command ID for each ask, so a lost answer is never replayed (a replay answers `code: null`).
        const args: ConfirmCodeArgs = { subject: { kind: "grant", project_id: p.project.id, verb }, command_id: newCommandId() };
        const issued = await call((t) => t.confirmCode(args));
        if (issued.code === null) {
          busy.current.delete(id);
          setLine(id, { phase: "ended", verb, message: "The server gave no confirm code. Confirm again.", again: true });
          return;
        }
        p.code = issued.code;
        await spend(id);
      } catch (e) {
        busy.current.delete(id);
        const err = asTransportError(e);
        if (err.kind === "unreachable") {
          setLine(id, { phase: "ask_unreachable", verb, message: null, again: false });
        } else if (isDownKind(err.kind)) {
          // The 3c banner shows it; there is nothing to spend.
          pending.current.delete(id);
          setLine(id, null);
        } else {
          const moved = err.refusal === "subject_moved";
          if (moved) {
            pending.current.delete(id);
            void readRequests();
          }
          setLine(id, { phase: "ended", verb, message: moved ? err.message : refusalLine(err), again: !moved });
        }
      }
    },
    [call, spend, readRequests, setLine],
  );

  const press = useCallback(
    (project: GrantProject, verb: GrantVerb) => {
      if (busy.current.has(project.id)) return;
      pending.current.set(project.id, { project, verb, code: null, spendId: null });
      setDone((d) => {
        if (!(project.id in d)) return d;
        const rest = { ...d };
        delete rest[project.id];
        return rest;
      });
      void ask(project.id);
    },
    [ask],
  );

  const retry = useCallback(
    (id: string) => {
      if (busy.current.has(id)) return;
      const p = pending.current.get(id);
      if (p === undefined) return;
      if (p.code !== null) void spend(id);
      else void ask(id);
    },
    [ask, spend],
  );

  const dismiss = useCallback(
    (id: string) => {
      if (busy.current.has(id)) return;
      pending.current.delete(id);
      setLine(id, null);
    },
    [setLine],
  );

  const inFlight = useCallback(
    (id: string) => {
      const phase = lines[id]?.phase;
      return phase === "asking" || phase === "spending";
    },
    [lines],
  );

  return { lines, done, press, retry, dismiss, inFlight };
}
