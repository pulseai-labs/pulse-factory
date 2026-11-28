// The d25 test data of the Settings page. Owner: w4.
import type { SettingsView } from "@pulse-factory/api-client";
import { CLEAR_ACTS } from "../../../src/test/fake-transport";
import type { Verbs } from "./verbs";

const SERVER_SCOPE = { kind: "server", project_id: null, agent_id: null } as const;
const BUILT_IN_SCOPE = { kind: "built_in", project_id: null, agent_id: null } as const;

export const SETTINGS: SettingsView = {
  schema_version: 1,
  project_id: null,
  agent_id: null,
  settings: [
    { key: "chat.deny_commands", value: ["rm -rf", "git push --force"], from: SERVER_SCOPE, built_in: ["rm -rf"], merge: "override", applies: "next_launch",
      layers: [{ scope: SERVER_SCOPE, value: ["rm -rf", "git push --force"], set_by: "cli", set_at: "2026-11-08T09:30:00Z" }], masked: [] },
    { key: "chat.propose_per_min", value: 6, from: BUILT_IN_SCOPE, built_in: 6, merge: "override", applies: "next_turn", layers: [], masked: [] },
    { key: "chat.self_turn_cap", value: 4, from: BUILT_IN_SCOPE, built_in: 4, merge: "override", applies: "next_turn", layers: [], masked: [] },
    // The four keys of the Orchestrator below the line (r2.s3.w5; 13f), at their built-in values. The grant line's bound reads
    // `autopilot.wake`, `autopilot.wakes_per_hour` and `chat.self_turn_cap` from the same view.
    { key: "authority.clear_acts", value: CLEAR_ACTS, from: BUILT_IN_SCOPE, built_in: CLEAR_ACTS, merge: "intersect", applies: "next_turn", layers: [], masked: [] },
    { key: "authority.rerun_checks_per_head", value: 1, from: BUILT_IN_SCOPE, built_in: 1, merge: "override", applies: "next_turn", layers: [], masked: [] },
    { key: "autopilot.wake", value: ["below"], from: BUILT_IN_SCOPE, built_in: ["below"], merge: "override", applies: "next_turn", layers: [], masked: [] },
    { key: "autopilot.wakes_per_hour", value: 6, from: BUILT_IN_SCOPE, built_in: 6, merge: "override", applies: "next_turn", layers: [], masked: [] },
  ],
};

export const verbs: Verbs = {
  settings_get: () => SETTINGS,
};
