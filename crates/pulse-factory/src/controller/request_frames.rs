//! The request frames of the stream (`r1.s4.w1`, G3 and R8): a second wire enum, `RequestFrame`, on the
//! same `GET /v1/stream`. `ChatFrame` does not change.
//!
//! The controller keeps the last `(revision, status, woken_at, result)` it sent of every request, the
//! generation of the claim it last sent and the live clear grants it last sent (`r2.s3.w5`). The wake's
//! time and the settle's result are set with no new revision, so they are in the key: a request that
//! is woken, or whose settle stores its result, sends one more `request` frame. After each `tick_all`, and after each request verb (the socket's or the
//! API's), it reads every run's requests and the claims, and sends one `request` frame for each request
//! that is new or changed and one `claim` frame when the generation changed. At start it fills the
//! snapshot without sending. A reader that connects gets the open requests and the claim as one
//! `requests` frame right after `hello`. A change that lands between that snapshot and the live frames
//! arrives twice, so a reader keys a request by `(id, revision, status)`.

use std::collections::BTreeMap;

use pf_api::types::{ClearGrant, RequestFrame, RequestSummary};

use super::{Controller, lock};

/// What the controller last sent.
#[derive(Default)]
pub(super) struct RequestWatch {
    seen: BTreeMap<String, RequestState>,
    /// The generation of the claim last sent: `None` before any claim.
    claim: Option<u64>,
    /// The live clear grants last sent, as (project, generation, `granted_at`), in the order the
    /// store gives them.
    grants: Vec<(String, u64, String)>,
}

/// What a request frame says of a request: the revision, the status, when the Orchestrator was
/// woken for it, and the result of its settle's effect.
type RequestState = (u32, String, Option<String>, Option<String>);

fn state_of(r: &RequestSummary) -> RequestState {
    (
        r.revision,
        r.status.clone(),
        r.woken_at.clone(),
        r.settled.as_ref().and_then(|s| s.result.clone()),
    )
}

fn grants_of(grants: &[ClearGrant]) -> Vec<(String, u64, String)> {
    grants
        .iter()
        .map(|g| (g.project_id.clone(), g.generation, g.granted_at.clone()))
        .collect()
}

impl Controller {
    /// Fill the snapshot with what is there now. It sends nothing.
    pub(super) fn prime_request_watch(&self) {
        let mut watch = lock(&self.chats.request_watch);
        if let Ok(all) = self.request_summaries(None, true) {
            watch.seen = all.iter().map(|r| (r.id.clone(), state_of(r))).collect();
        }
        if let Ok(claim) = self.current_claim_record() {
            watch.claim = claim.map(|c| c.generation);
        }
        if let Ok(grants) = self.live_grant_records() {
            watch.grants = grants_of(&grants);
        }
    }

    /// Send a frame for each request that is new or changed, and for a claim that changed.
    pub(super) fn publish_request_frames(&self) {
        let mut watch = lock(&self.chats.request_watch);
        let Ok(all) = self.request_summaries(None, true) else {
            return;
        };
        let claim = self.current_claim_record().ok();
        // A reader that is not there is not an error.
        let send = |frame: RequestFrame| {
            let _ = self.chats.request_frames.send(frame);
        };
        if let Some(claim) = claim {
            let generation = claim.as_ref().map(|c| c.generation);
            if generation != watch.claim {
                watch.claim = generation;
                send(RequestFrame::Claim { claim });
            }
        }
        // The live grants: one frame with all of them when the set differs from the last one sent.
        if let Ok(grants) = self.live_grant_records() {
            let now = grants_of(&grants);
            if now != watch.grants {
                watch.grants = now;
                send(RequestFrame::Grants { grants });
            }
        }
        for r in &all {
            let now = state_of(r);
            if watch.seen.get(&r.id) != Some(&now) {
                watch.seen.insert(r.id.clone(), now);
                send(RequestFrame::Request { request: r.clone() });
            }
        }
        drop(watch);
        // The notices follow the frames (`r2.s11.w3`): one for each request event that lacks one.
        self.run_notices(&all);
    }

    /// The `requests` frame of a new stream: the open requests, the claim and the live grants.
    pub(super) fn requests_frame(&self) -> Result<RequestFrame, String> {
        Ok(RequestFrame::Requests {
            requests: self.request_summaries(None, false)?,
            claim: self.current_claim_record()?,
            grants: self.live_grant_records()?,
        })
    }
}
