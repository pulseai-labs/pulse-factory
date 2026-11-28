// The d25 test data of the Projects page. Owner: w5 (its `folder_list` answer goes in `verbs`).
import type { DeviceGrantArgs, FolderList, GrantChanged, ProjectList } from "@pulse-factory/api-client";
import { clearGrant, folderEntry, project } from "../../../src/test/fake-transport";
import type { Verbs } from "./verbs";

export const PROJECTS: ProjectList = {
  schema_version: 1,
  projects: [
    { ...project(1, "pulse-factory"), created_at: "2026-11-08T09:00:00Z" },
    { ...project(2, "pilot-fourseat"), created_at: "2026-11-08T09:02:00Z" },
  ],
};

/**
 * The home folder of the fixtures' server, `/home/dev`, the root of the projects above: what the Add a
 * project dialog lists (11f). `pilot-fourseat` and `pulse-factory` are projects already, so their rows say
 * so; `scratch` is a plain folder, so picking it shows the `git init` tip.
 */
export const FOLDERS: FolderList = {
  schema_version: 1,
  home: "/home/dev",
  path: "/home/dev",
  parent: null,
  repo: null,
  entries: [
    folderEntry("notes"),
    folderEntry("pilot-fourseat", { git: true, branch: "main", project_id: "P-2" }),
    folderEntry("pulse-factory", { git: true, branch: "main", project_id: "P-1" }),
    folderEntry("pulse-trader", { git: true, branch: "main" }),
    folderEntry("scratch"),
  ],
  truncated: false,
};

/** The device's holder label, as the controller writes it into `granted_by` (`device D-1 (MacBook)`). */
const HOLDER = "device D-1 (MacBook)";
const projectOf = (args: unknown): string => (args as DeviceGrantArgs).project_id;

/** The answer of a grant the page gives (13d, 13e, 13i): generation 1, at the paused clock's time. */
const given = (args: unknown): GrantChanged => ({
  schema_version: 1,
  replayed: false,
  grant: clearGrant(projectOf(args), { granted_by: HOLDER, granted_at: "2026-11-08T14:47:00.000Z" }),
});

/** The answer of a grant the page ends (13h). */
const ended = (args: unknown): GrantChanged => ({
  schema_version: 1,
  replayed: false,
  grant: clearGrant(projectOf(args), { granted_by: "cli", granted_at: "2026-11-08T09:30:00.000Z", live: false, revoked_by: HOLDER, revoked_at: "2026-11-08T14:47:00.000Z" }),
});

// The module answers no `project_add` and no `project_remove`: the screenshots show no submit. The grant verbs (r2.s3.w5)
// are the grant line's: the line is on this page.
export const verbs: Verbs = {
  project_list: () => PROJECTS,
  folder_list: () => FOLDERS,
  grant_clear: given,
  grant_revoke: ended,
};
