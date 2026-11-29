// The box "Turns it can start on its own" (13d, 13h, 13i, 13e): the wake bound of a project's grant, in the form
// its settings give, and, on the grant line, the line of the three values. It reads the settings when it mounts,
// so each open of the block, the dialog or the toggle reads again. A failed read shows one line and Retry now,
// and no numbers.
import { Button, Icon } from "../ui";
import "../styles/grant.css";
import { useWakeBound } from "./useWakeBound";

export function BoundBox(props: { projectId: string; values?: boolean }) {
  const { projectId, values = false } = props;
  const { state, reload } = useWakeBound(projectId);
  return (
    <div className="grant-bound" data-testid="grant-bound">
      <span className="grant-bound-label">
        <span className="grant-bound-icon">
          <Icon name="zap" size={12} />
        </span>
        Turns it can start on its own
      </span>
      {state.phase === "loading" ? <span className="grant-bound-text grant-bound-quiet">Reading the settings.</span> : null}
      {state.phase === "failed" ? (
        <span className="grant-bound-fail" role="alert">
          <span className="grant-bound-text">The bound could not be read from the settings.</span>
          <Button size="sm" onClick={reload}>
            Retry now
          </Button>
        </span>
      ) : null}
      {state.phase === "ready" ? (
        <>
          <span className="grant-bound-text">{state.bound.text}</span>
          {values ? <span className="grant-bound-values">{state.bound.values}</span> : null}
        </>
      ) : null}
    </div>
  );
}
