import { QueryClient } from "@tanstack/react-query";
import { describe, expect, expectTypeOf, it } from "vitest";
import type { ProjectSummary } from "#libs/api";
import { dockerQueries } from "#modules/common/api/docker-queries.ts";
import { valueRead, type VersionedAnswer } from "#modules/common/api/value-read.ts";

describe("valueRead", () => {
  it("gives the value of a read", () => {
    const read = valueRead({ queryKey: ["read"] });

    expect(read.select?.({ value: ["alpha"], versions: [] })).toEqual(["alpha"]);
  });

  it("keeps the key typed as the answer the cache holds", () => {
    const queryClient = new QueryClient();
    const { queryKey } = dockerQueries.projects();
    const answer = { value: [], versions: [{ kind: "containers", version: "3fc610a21b0dcc9b" }] } as const;

    queryClient.setQueryData(queryKey, { value: [], versions: [...answer.versions] });

    expectTypeOf(queryClient.getQueryData(queryKey)).toEqualTypeOf<VersionedAnswer<ProjectSummary[]> | undefined>();
    expect(queryClient.getQueryData(queryKey)).toEqual(answer);
  });
});
