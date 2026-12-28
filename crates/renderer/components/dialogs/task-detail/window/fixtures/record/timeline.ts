/** The lane of the Route card. The cases of `tests/unit/route-timeline-layout.test.ts` are among the inputs. */
import { layoutRouteTimeline, segmentAtPercent, type TimelineSegment } from '../../../../../../../../src/renderer/components/dialogs/task-detail/completed/route-timeline-layout';
import type { TaskReportActivityBand, TaskReportActivityKind, TaskReportRouteColumn } from '../../../../../../../../src/shared/types';

const [SECOND, MINUTE, HOUR] = [1_000, 60_000, 3_600_000];
const at = (offsetMs: number): string => new Date(Date.parse('2026-11-02T09:00:00.000Z') + offsetMs).toISOString();
const band = (kind: TaskReportActivityKind, startMs: number, durationMs: number, swimlaneId: string | null = 'executing'): TaskReportActivityBand => ({ kind, startedAt: at(startMs), durationMs, swimlaneId });
const column = (swimlaneId: string, color: string, visits: Array<[number, number]>): TaskReportRouteColumn => ({
  swimlaneId, name: swimlaneId, color, icon: null, role: null, totalMs: 0, activeMs: null, waitingMs: null,
  visits: visits.map(([startMs, durationMs]) => ({ startedAt: at(startMs), durationMs, activeMs: null, waitingMs: null })),
} as TaskReportRouteColumn);
const unreadable = (kind: TaskReportActivityKind): TaskReportActivityBand => ({ kind, startedAt: 'not a date', durationMs: 5 * MINUTE, swimlaneId: 'executing' });

type Lane = [TaskReportActivityBand[], TaskReportRouteColumn[], string | null, string | null];
const kinds = [band('active', 0, 10 * MINUTE), band('waiting', 10 * MINUTE, 10 * MINUTE), band('approval', 20 * MINUTE, 20 * MINUTE)];
const lanes: Lane[] = [
  [[], [], at(0), at(HOUR)],
  [[band('active', 0, MINUTE)], [], at(0), at(0)],
  [[band('active', 0, 10 * MINUTE), band('active', 11 * MINUTE, 5 * MINUTE), band('waiting', 20 * MINUTE, 5 * MINUTE)], [], at(0), at(25 * MINUTE)],
  [[band('active', 0, 2 * MINUTE), band('waiting', 2 * MINUTE, 15 * SECOND), band('waiting', 2 * MINUTE + 93 * SECOND, 10 * SECOND), band('active', 2 * MINUTE + 103 * SECOND, MINUTE)], [], at(0), at(2 * MINUTE + 163 * SECOND)],
  [[band('active', 10 * MINUTE, 10 * MINUTE)], [], at(0), at(30 * MINUTE)],
  [[band('active', 0, 3 * HOUR), band('waiting', 3 * HOUR, 48 * HOUR), band('active', 51 * HOUR, 30 * MINUTE)], [], at(0), at(51 * HOUR + 30 * MINUTE)],
  [[band('active', 0, HOUR), band('waiting', HOUR, 10 * HOUR), band('active', 11 * HOUR, HOUR, 'review')], [column('executing', '#3b82f6', [[0, 11 * HOUR]]), column('review', '#a855f7', [[11 * HOUR, HOUR]])], at(0), at(12 * HOUR)],
  [[band('active', 0, 10 * MINUTE), band('waiting', 5 * MINUTE, 10 * MINUTE)], [], at(0), at(15 * MINUTE)],
  // The span.
  [[band('active', 2 * HOUR, HOUR)], [], at(0), at(HOUR)],
  [[band('active', -2 * HOUR, HOUR)], [], at(0), at(HOUR)],
  [[band('active', -10 * MINUTE, 20 * MINUTE)], [], at(0), at(30 * MINUTE)],
  [[band('active', 20 * MINUTE, 30 * MINUTE)], [], at(0), at(30 * MINUTE)],
  [[band('active', 5 * MINUTE, 10 * MINUTE), band('waiting', 25 * MINUTE, 5 * MINUTE)], [], null, null],
  [[unreadable('active'), band('waiting', 5 * MINUTE, 10 * MINUTE)], [], at(0), at(20 * MINUTE)],
  [[unreadable('active'), band('waiting', 5 * MINUTE, 10 * MINUTE)], [], null, null],
  [[unreadable('active')], [], null, null],
  [[unreadable('active')], [], at(0), at(HOUR)],
  [[band('active', 0, 10 * MINUTE)], [], 'soon', at(5 * MINUTE)],
  [[band('active', 0, 30 * MINUTE)], [column('executing', '#3b82f6', [[0, 10 * MINUTE], [20 * MINUTE, 10 * MINUTE], [3 * HOUR, 10 * MINUTE]])], at(0), at(30 * MINUTE)],
  // Short gaps at the ends.
  [[band('active', 0, 10 * MINUTE)], [], at(0), at(11 * MINUTE)],
  [[band('active', 0, 10 * MINUTE)], [], at(0), at(10 * MINUTE + 90 * SECOND)],
  [[band('active', 30 * SECOND, 10 * MINUTE)], [], at(0), at(10 * MINUTE + 30 * SECOND)],
  // A band inside another one, one with no length, out of order, and one of another column.
  [[band('active', 0, 20 * MINUTE), band('waiting', 5 * MINUTE, 5 * MINUTE), band('active', 21 * MINUTE, 0), band('active', 20 * MINUTE, 5 * MINUTE, 'review')], [], at(0), at(25 * MINUTE)],
  [[band('waiting', 10 * MINUTE, 5 * MINUTE), band('active', 0, 10 * MINUTE), band('waiting', 15 * MINUTE, 5 * MINUTE, null)], [], at(0), at(20 * MINUTE)],
  // Exactly two hours, a little more, and a gap that folds.
  [[band('waiting', 0, 2 * HOUR), band('active', 2 * HOUR, HOUR)], [], at(0), at(3 * HOUR)],
  [[band('waiting', 0, 2 * HOUR + 1), band('active', 2 * HOUR + 1, HOUR)], [], at(0), at(3 * HOUR + 1)],
  [[band('active', 0, HOUR), band('active', 5 * HOUR, HOUR)], [column('review', '#a855f7', [[3 * HOUR, HOUR], [-HOUR, 2 * HOUR]]), column('executing', '#3b82f6', [[2 * HOUR, 30 * MINUTE], [2 * HOUR, 0]])], at(0), at(6 * HOUR)],
  // A long approval does not fold.
  [[band('approval', 0, 3 * HOUR), band('active', 3 * HOUR, HOUR)], [], at(0), at(4 * HOUR)],
  // Two that start at once.
  [[band('active', 0, 10 * MINUTE), band('waiting', 0, 5 * MINUTE)], [], at(0), at(10 * MINUTE)],
  [[band('active', 0, 10 * MINUTE), band('active', 0, 5 * MINUTE)], [], at(0), at(10 * MINUTE)],
  [[band('active', 0, 5 * MINUTE), band('active', 0, 10 * MINUTE, 'review')], [], at(0), at(10 * MINUTE)],
];

type Point = [TimelineSegment[], number];
const segments = layoutRouteTimeline(kinds, [], at(0), at(40 * MINUTE))?.segments ?? [];
const points: Point[] = [...[0, 24.9, 25, 49.9, 50, 100, -1].map((percent): Point => [segments, percent]), [[], 10]];

export default {
  'route-timeline': { call: layoutRouteTimeline, inputs: lanes },
  'segment-at-percent': { call: segmentAtPercent, inputs: points },
};
