// The Give dialog (13i): "Give the Orchestrator the grant for <project>?". A modal over the page: the allows
// text, the wake bound, Give the grant and Cancel. It holds no code field: the confirm code is fetched and spent
// with nothing on screen, as it is for an answer. Giving closes the dialog and runs the press; Cancel and Escape
// close it with no call, and focus returns to the control that opened it.
import { useEffect, useId, useRef } from "react";
import { createPortal } from "react-dom";
import { Avatar, Button, agentLook } from "../ui";
import "../styles/grant.css";
import { BoundBox } from "./BoundBox";

/** What the grant allows: the one sentence of 13d, 13h and 13i. */
export const GRANT_ALLOWS =
  "The Orchestrator may settle halts below the line in this project (a stall, a lost seat, a red check, or a conflict on an item’s own PR), inside the run’s armed launch count, and nothing else.";

export function GrantDialog(props: { projectId: string; projectName: string; onGive(): void; onCancel(): void }) {
  const { projectId, projectName, onGive, onCancel } = props;
  const titleId = useId();
  const opener = useRef<Element | null>(document.activeElement);
  const cancelRef = useRef(onCancel);
  cancelRef.current = onCancel;
  const actions = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const from = opener.current;
    actions.current?.querySelector("button")?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") cancelRef.current();
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
      // Focus goes back to the control that opened the dialog, when it is still on the page.
      if (from instanceof HTMLElement && from.isConnected) from.focus();
    };
  }, []);

  return createPortal(
    <div className="grant-overlay">
      <div className="grant-dialog" role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <div className="grant-dialog-head">
          <span className="grant-dialog-tile">
            <Avatar agent={agentLook("orchestrator")} size={24} />
          </span>
          <h3 id={titleId} className="grant-dialog-title">{`Give the Orchestrator the grant for ${projectName}?`}</h3>
          <p className="grant-dialog-text">{GRANT_ALLOWS}</p>
        </div>
        <BoundBox projectId={projectId} />
        <div className="grant-dialog-actions" ref={actions}>
          <Button variant="primary" size="xl" onClick={onGive}>
            Give the grant
          </Button>
          <button type="button" className="grant-dialog-cancel" onClick={onCancel}>
            Cancel
          </button>
        </div>
      </div>
    </div>,
    document.body,
  );
}
