// AC-9 (r2.s3.w5): the clear grants in the requests state, on fixed sequences, and `parseRequestFrame` of `grants`.
import type { GrantChanged } from "@pulse-factory/api-client";
import { describe, expect, it } from "vitest";
import { INITIAL_REQUESTS, reduceRequests, type RequestsAction, type RequestsState } from "../state/requests";
import { parseStreamEvent } from "../transport/types";
import { clearGrant, requestFrames, requestSummary } from "./fake-transport";

function run(actions: RequestsAction[], from: RequestsState = INITIAL_REQUESTS): RequestsState {
  return actions.reduce(reduceRequests, from);
}

const frame = (f: ReturnType<(typeof requestFrames)[keyof typeof requestFrames]>): RequestsAction => ({
  type: "frame",
  frame: f,
});

const changed = (patch: Parameters<typeof clearGrant>[1] = {}, project = "P-1"): RequestsAction => {
  const grant = clearGrant(project, patch);
  const answer: GrantChanged = { schema_version: 1, replayed: false, grant };
  return { type: "granted", changed: answer };
};

describe("the grants in the requests state", () => {
  it("starts with none and not loaded", () => {
    expect(INITIAL_REQUESTS.grants).toEqual({});
    expect(INITIAL_REQUESTS.grantsLoaded).toBe(false);
  });

  it("takes the live grants of a `requests` frame, by project, and marks them loaded", () => {
    const state = run([frame(requestFrames.requests([], null, [clearGrant("P-1"), clearGrant("P-2", { generation: 3 })]))]);
    expect(Object.keys(state.grants).sort()).toEqual(["P-1", "P-2"]);
    expect(state.grants["P-2"]?.generation).toBe(3);
    expect(state.grantsLoaded).toBe(true);
  });

  it("reads a `requests` frame with no `grants` key as no live grant", () => {
    const state = run([frame(requestFrames.requests([], null, [clearGrant("P-1")])), frame(requestFrames.requests([]))]);
    expect(state.grants).toEqual({});
    expect(state.grantsLoaded).toBe(true);
  });

  it("replaces the set with a `grants` frame, and an empty one ends them all", () => {
    const first = run([frame(requestFrames.grants([clearGrant("P-1")]))]);
    expect(Object.keys(first.grants)).toEqual(["P-1"]);
    expect(first.grantsLoaded).toBe(true);
    const second = run([frame(requestFrames.grants([clearGrant("P-2")]))], first);
    expect(Object.keys(second.grants)).toEqual(["P-2"]);
    const third = run([frame(requestFrames.grants([]))], second);
    expect(third.grants).toEqual({});
  });

  it("replaces the set with the grants of a `requests` read", () => {
    const state = run([{ type: "read", list: { schema_version: 1, open: 0, requests: [], claim: null, grants: [clearGrant("P-3")] } }]);
    expect(Object.keys(state.grants)).toEqual(["P-3"]);
    const none = run([{ type: "read", list: { schema_version: 1, open: 0, requests: [], claim: null } }], state);
    expect(none.grants).toEqual({});
  });

  it("applies a `granted` answer: a live row sets the project, an ended one removes it", () => {
    const on = run([changed({ generation: 2 })]);
    expect(on.grants["P-1"]?.generation).toBe(2);
    const off = run([changed({ generation: 2, live: false, revoked_by: "cli", revoked_at: "2026-11-28T10:00:00Z" })], on);
    expect(off.grants).toEqual({});
  });

  it("ignores a `granted` answer of a lower generation than the held one", () => {
    const held = run([changed({ generation: 3 })]);
    const same = run([changed({ generation: 2 })], held);
    expect(same).toBe(held);
    const revoke = run([changed({ generation: 2, live: false })], held);
    expect(revoke.grants["P-1"]?.generation).toBe(3);
  });

  it("keeps the same state object when a frame changes nothing", () => {
    const state = run([frame(requestFrames.grants([clearGrant("P-1")]))]);
    expect(run([frame(requestFrames.grants([clearGrant("P-1")]))], state)).toBe(state);
  });

  it("holds the grants of other projects when one project's answer arrives", () => {
    const state = run([frame(requestFrames.grants([clearGrant("P-1"), clearGrant("P-2")])), changed({ live: false, generation: 1 }, "P-1")]);
    expect(Object.keys(state.grants)).toEqual(["P-2"]);
  });
});

describe("a request frame that adds `woken_at` or a settle result", () => {
  it("applies a frame at the same revision and status that gains `woken_at`", () => {
    const open = requestSummary("R-1", { line: "below" });
    const woken = { ...open, woken_at: "2026-11-28T09:40:00.000Z" };
    const state = run([frame(requestFrames.request(open)), frame(requestFrames.request(woken))]);
    expect(state.byId["R-1"]?.woken_at).toBe("2026-11-28T09:40:00.000Z");
  });

  it("applies a frame at the same revision and status that gains `settled.result`, and never loses it", () => {
    const base = requestSummary("R-2", {
      status: "answered",
      answered_at: "2026-11-28T10:00:00.000Z",
      verbs: [],
      settled: { act: "resume", reason: "re-attach", session: "S-2", project: "P-1", generation: 1, agent: "orchestrator" },
    });
    const withResult = { ...base, settled: { ...base.settled!, result: "attached" } };
    const state = run([frame(requestFrames.request(base)), frame(requestFrames.request(withResult))]);
    expect(state.byId["R-2"]?.settled?.result).toBe("attached");
    const again = run([frame(requestFrames.request(base))], state);
    expect(again.byId["R-2"]?.settled?.result).toBe("attached");
  });

  it("keeps a duplicate frame as a no-op", () => {
    const open = requestSummary("R-1", { line: "below", woken_at: "2026-11-28T09:40:00.000Z" });
    const state = run([frame(requestFrames.request(open))]);
    expect(run([frame(requestFrames.request({ ...open }))], state)).toBe(state);
  });
});

describe("parseStreamEvent of a `grants` frame", () => {
  it("keeps a frame whose `grants` is an array", () => {
    const event = { event: "request_frame", frame: { type: "grants", grants: [clearGrant("P-1")] } };
    expect(parseStreamEvent(event)).toEqual(event);
    const empty = { event: "request_frame", frame: { type: "grants", grants: [] } };
    expect(parseStreamEvent(empty)).toEqual(empty);
  });

  it("drops a frame whose `grants` is not an array or is missing", () => {
    expect(parseStreamEvent({ event: "request_frame", frame: { type: "grants", grants: "none" } })).toBeNull();
    expect(parseStreamEvent({ event: "request_frame", frame: { type: "grants", grants: { P_1: 1 } } })).toBeNull();
    expect(parseStreamEvent({ event: "request_frame", frame: { type: "grants" } })).toBeNull();
  });
});
