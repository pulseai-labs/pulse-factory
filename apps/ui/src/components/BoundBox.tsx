// The box "Turns it can start on its own" (13d, 13h, 13i): the wake bound of a project's grant, in the form its
// settings give, and, on the grant line, the line of the three values. It reads the settings when it mounts, so
// each open of the block or the dialog reads again. A failed read shows one line and Retry now, and no numbers.
// The start card (13e) draws no box: `BoundParagraph` puts the bound's sentences into the toggle's grey text.
import { Button, Icon } from "../ui";
import "../styles/grant.css";
import { useWakeBound } from "./useWakeBound";

/** The line of a failed read: no numbers, and Retry now. */
function BoundFailed(props: { onRetry(): void }) {
  return (
    <span className="grant-bound-fail" role="alert">
      <span className="grant-bound-text">The bound could not be read from the settings.</span>
      <Button size="sm" onClick={props.onRetry}>
        Retry now
      </Button>
    </span>
  );
}

/**
 * The bound as plain sentences inside a paragraph (13e: the toggle's grey text, with no box and no label): `before`,
 * the bound's sentences, then `after`. While the read runs the paragraph holds `before` and `after` only, so it never
 * says "Reading the settings."; a failed read shows its line under the paragraph, with no numbers.
 */
export function BoundParagraph(props: { projectId: string; className: string; before: string; after: string }) {
  const { projectId, className, before, after } = props;
  const { state, reload } = useWakeBound(projectId);
  return (
    <>
      <span className={className}>
        {before}
        {state.phase === "ready" ? <span data-testid="grant-bound-sentences">{` ${state.bound.text}`}</span> : null}
        {` ${after}`}
      </span>
      {state.phase === "failed" ? <BoundFailed onRetry={reload} /> : null}
    </>
  );
}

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
      {state.phase === "failed" ? <BoundFailed onRetry={reload} /> : null}
      {state.phase === "ready" ? (
        <>
          <span className="grant-bound-text">{state.bound.text}</span>
          {values ? <span className="grant-bound-values">{state.bound.values}</span> : null}
        </>
      ) : null}
    </div>
  );
}
