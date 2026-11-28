// Reads the three settings the wake bound rests on, for one project and the Orchestrator (r2.s3.w5, step 11):
// `autopilot.wake`, `autopilot.wakes_per_hour` and `chat.self_turn_cap`. It makes one `settingsGet` call when it
// mounts and again when `reload` runs, never at page start and never on a timer. A failed read leaves no numbers.
import { useCallback, useEffect, useRef, useState } from "react";
import { asTransportError, useConnection } from "../state/connection";
import { wakeBound, type WakeBound } from "./wakeBound";

export type BoundState =
  | { phase: "loading" }
  | { phase: "ready"; bound: WakeBound }
  | { phase: "failed"; message: string };

/** The agent whose settings the bound reads: the one built-in agent a halt wakes (Q7). */
const AGENT = "orchestrator";

export function useWakeBound(projectId: string): { state: BoundState; reload(): void } {
  const { call } = useConnection();
  const [state, setState] = useState<BoundState>({ phase: "loading" });
  const [round, setRound] = useState(0);
  const live = useRef(true);

  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  useEffect(() => {
    let current = true;
    setState({ phase: "loading" });
    call((t) => t.settingsGet({ project_id: projectId, agent_id: AGENT })).then(
      (view) => {
        if (!current || !live.current) return;
        const by = new Map(view.settings.map((s) => [s.key, s.value]));
        const wake = by.get("autopilot.wake");
        const perHour = by.get("autopilot.wakes_per_hour");
        const cap = by.get("chat.self_turn_cap");
        if (!Array.isArray(wake) || typeof wake[0] !== "string" || typeof perHour !== "number" || typeof cap !== "number") {
          setState({ phase: "failed", message: "The server did not send the three settings of the bound." });
          return;
        }
        setState({ phase: "ready", bound: wakeBound({ wake: wake[0], perHour, cap }) });
      },
      (e) => {
        if (!current || !live.current) return;
        setState({ phase: "failed", message: asTransportError(e).message });
      },
    );
    return () => {
      current = false;
    };
  }, [call, projectId, round]);

  const reload = useCallback(() => setRound((n) => n + 1), []);
  return { state, reload };
}
