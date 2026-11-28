import { yaml } from "@codemirror/lang-yaml";
import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { composeServiceKeys } from "./compose-marks.ts";

/** A compose file with a quoted service, a nested `services` key, and a top-level key after its services. */
const compose = `name: immich
services:
  server:
    image: ghcr.io/immich-app/immich-server
    environment:
      services: not-a-service
  "db":
    image: postgres:16
volumes:
  data:
`;

/** The services of `state`, once parsed to its end, as an editor that just opened a file may not have yet. */
function keysOf(state: EditorState) {
  return composeServiceKeys(state, ensureSyntaxTree(state, state.doc.length, 1_000) ?? undefined);
}

describe("composeServiceKeys", () => {
  it("lists the top-level services in order, unquoted, and nothing nested", () => {
    const state = EditorState.create({ doc: compose, extensions: [yaml()] });

    expect(keysOf(state)).toEqual([
      { name: "server", from: compose.indexOf("server:") },
      { name: "db", from: compose.indexOf('"db"') },
    ]);
  });

  it("finds a service added by an edit", () => {
    const state = EditorState.create({ doc: compose, extensions: [yaml()] });

    const edited = state.update({
      changes: { from: compose.indexOf("volumes:"), insert: "  redis:\n    image: redis\n" },
    });

    expect(keysOf(edited.state).map(key => key.name)).toEqual(["server", "db", "redis"]);
  });

  it("finds none in a file without services", () => {
    expect(keysOf(EditorState.create({ doc: "name: empty\n", extensions: [yaml()] }))).toEqual([]);
  });
});
