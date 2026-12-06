import { describe, expect, it } from "vitest";
import type { ContainerMetrics, ProjectContainer, ProjectDetail } from "#libs/api";
import { noMetrics } from "./metric-format.ts";
import { statusDotClasses } from "./project-status.ts";
import { serviceMarks } from "./service-marks.ts";

/** The container `replica` of `service`, its id `letter` 64 times, in `state`. */
function container(service: string, letter: string, replica: number, state: "running" | "exited"): ProjectContainer {
  return {
    id: letter.repeat(64),
    name: `alpha-${service}-${replica}`,
    service,
    replica,
    image: "nginx:alpine",
    state,
    health: null,
    restartCount: 0,
    ports: [],
  };
}

/** Alpha: `web`, one of its two containers running, and `db`, stopped. */
const detail: ProjectDetail = {
  summary: {
    name: "alpha",
    icon: null,
    category: null,
    status: "partial",
    serviceCount: 2,
    runningCount: 1,
    unhealthyCount: 0,
    containerIds: ["a", "b", "c"].map(letter => letter.repeat(64)),
    updateAvailable: false,
  },
  services: [
    {
      name: "web",
      status: "partial",
      runningCount: 1,
      unhealthyCount: 0,
      containers: [container("web", "a", 1, "running"), container("web", "b", 2, "exited")],
    },
    {
      name: "db",
      status: "stopped",
      runningCount: 0,
      unhealthyCount: 0,
      containers: [container("db", "c", 1, "exited")],
    },
  ],
};

/** A frame's metrics of a container, its CPU and memory as given. */
const metrics = (cpuPercent: number | null, memoryUsage: number): ContainerMetrics => ({
  ...noMetrics,
  cpuPercent,
  memoryUsage,
});

describe("serviceMarks", () => {
  it("marks each service by the dot of its status and how many of its containers run, its figures dashes before any frame", () => {
    const marks = serviceMarks({ detail, isNotInstalled: false, stats: {} });

    expect(marks).toEqual(
      new Map([
        ["web", { count: "1/2", cpu: "—", memory: "—", dotClassName: statusDotClasses.partial }],
        ["db", { count: "0/1", cpu: "—", memory: "—", dotClassName: statusDotClasses.stopped }],
      ]),
    );
  });

  it("adds the CPU and memory its containers use, those of a frame alone", () => {
    const stats = { ["a".repeat(64)]: metrics(12, 1024 * 1024), ["b".repeat(64)]: metrics(null, 512 * 1024) };
    const marks = serviceMarks({ detail, isNotInstalled: false, stats });

    expect(marks?.get("web")).toEqual({
      count: "1/2",
      cpu: "12.0%",
      memory: "1.5 MiB",
      dotClassName: statusDotClasses.partial,
    });

    expect(marks?.get("db")).toEqual({ count: "0/1", cpu: "—", memory: "—", dotClassName: statusDotClasses.stopped });
  });

  it("writes a CPU no frame measured yet as a dash, not as zero", () => {
    const marks = serviceMarks({ detail, isNotInstalled: false, stats: { ["a".repeat(64)]: metrics(null, 1024) } });

    expect(marks?.get("web")).toMatchObject({ cpu: "—", memory: "1 KiB" });
  });

  it("marks no service of an app that is not installed, and tells nothing while Docker does not", () => {
    expect(serviceMarks({ detail: undefined, isNotInstalled: true, stats: {} })).toEqual(new Map());
    expect(serviceMarks({ detail: undefined, isNotInstalled: false, stats: {} })).toBeNull();
  });
});
