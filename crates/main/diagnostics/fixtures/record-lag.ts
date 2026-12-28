// The lag monitor on clocks the script moves by hand. Its module keeps everything it counts, so the whole
// run is one case.
import { mock } from 'node:test';
import {
  getEventLoopLagReport,
  isBlockRecord,
  recordRelayedSyncSpan,
  recordSyncSpan,
  relayLagRecord,
  relaySlowSyncSpans,
  setLagRecordSink,
  setSyncSpanLabelSink,
  slowSyncWorkSince,
  startEventLoopLagMonitor,
  stopEventLoopLagMonitor,
  timeSyncWork,
  type LagRecord,
} from '../../../../src/main/diagnostics/event-loop-lag';

/** `turn`: the 100 ms timer runs this much late. A span's label may hold `#`, which `times` counts up. */
export type LagStep =
  | { do: 'start' | 'stop' | 'relayOn' | 'relayOff' | 'labelsOn' | 'labelsOff' | 'sinkOn' | 'sinkOff' }
  | { do: 'turn'; lateMs: number; times?: number }
  | { do: 'own' | 'relayed' | 'work'; label: string; ms: number; times?: number }
  | { do: 'nested'; labels: string[]; ms: number }
  | { do: 'since'; agoMs: number }
  | { do: 'relayRecord'; from: string; record: LagRecord }
  | { do: 'report' };

const START = Date.parse('2026-11-24T04:00:00.000Z');

function lagRun(steps: LagStep[]) {
  let elapsed = 1000;
  const realNow = performance.now;
  performance.now = () => elapsed;
  mock.timers.enable({ apis: ['setInterval', 'Date'], now: START });
  const happened: unknown[] = [];
  const nest = (labels: string[], ms: number): void => {
    const [label, ...inner] = labels;
    if (label === undefined) return;
    timeSyncWork(label, () => {
      elapsed += ms;
      nest(inner, ms);
    });
  };
  const run = (step: LagStep): void => {
    switch (step.do) {
      case 'start': return startEventLoopLagMonitor();
      case 'stop': return stopEventLoopLagMonitor();
      case 'relayOn': return relaySlowSyncSpans((label, ms) => { happened.push({ relay: label, ms }); });
      case 'relayOff': return relaySlowSyncSpans(null);
      case 'labelsOn': return setSyncSpanLabelSink((label) => { happened.push({ label }); });
      case 'labelsOff': return setSyncSpanLabelSink(null);
      case 'sinkOn': return setLagRecordSink((record, from) => { happened.push({ record, from, block: isBlockRecord(record) }); });
      case 'sinkOff': return setLagRecordSink(null);
      case 'turn':
        for (let index = 0; index < (step.times ?? 1); index += 1) {
          elapsed += 100 + step.lateMs;
          mock.timers.tick(100);
        }
        return;
      case 'own':
      case 'relayed':
      case 'work':
        for (let index = 0; index < (step.times ?? 1); index += 1) {
          const label = step.label.replace('#', String(index));
          if (step.do === 'own') recordSyncSpan(label, step.ms);
          else if (step.do === 'relayed') recordRelayedSyncSpan(label, step.ms);
          else timeSyncWork(label, () => { elapsed += step.ms; });
        }
        return;
      case 'nested': return nest(step.labels, step.ms);
      case 'since': happened.push({ since: slowSyncWorkSince(Date.now() - step.agoMs) }); return;
      case 'relayRecord': return relayLagRecord(step.from, step.record);
      case 'report': happened.push({ report: getEventLoopLagReport() });
    }
  };
  try {
    steps.forEach(run);
  } finally {
    stopEventLoopLagMonitor();
    mock.timers.reset();
    performance.now = realNow;
  }
  return happened;
}

const steps: LagStep[] = [
  { do: 'report' },
  { do: 'own', label: 'nobody-counts', ms: 500 },
  { do: 'relayed', label: 'worker:nobody-counts', ms: 500 },
  { do: 'labelsOn' },
  { do: 'nested', labels: ['outer', 'middle', 'inner'], ms: 30 },
  { do: 'relayOn' },
  { do: 'nested', labels: ['graph:layout', 'graph:vectors'], ms: 9 },
  { do: 'own', label: 'search:knn', ms: 15.9 },
  { do: 'relayed', label: 'worker:not-here', ms: 40 },
  { do: 'relayOff' },
  { do: 'labelsOff' },
  { do: 'sinkOn' },
  { do: 'start' },
  { do: 'start' },
  { do: 'turn', lateMs: 0.4 },
  { do: 'turn', lateMs: 74.9 },
  { do: 'turn', lateMs: 75 },
  { do: 'work', label: 'db:transaction', ms: 3.9 },
  { do: 'work', label: 'db:transaction', ms: 16 },
  { do: 'work', label: 'db:transaction', ms: 1319.5 },
  { do: 'turn', lateMs: -3 },
  { do: 'relayed', label: 'pty-host:pty:spawn', ms: 25.5 },
  { do: 'relayed', label: 'pty-host:spawn-worker:exec:spawn:git', ms: 300 },
  { do: 'relayRecord', from: 'pty-host', record: { kind: 'window', at: '2026-11-24T04:00:00.000Z', maxMs: 25, p99Ms: 16.5, meanMs: 8, note: 'stall-profiler' } },
  { do: 'relayRecord', from: 'pty-host', record: { kind: 'window', at: '2026-11-24T04:00:00.000Z', maxMs: 24.9, p99Ms: 16, meanMs: 8 } },
  { do: 'since', agoMs: 100 },
  { do: 'since', agoMs: 99 },
  { do: 'report' },
  { do: 'sinkOff' },
  { do: 'turn', lateMs: 900.5, times: 121 },
  { do: 'own', label: 'own-#', ms: 100, times: 201 },
  { do: 'relayed', label: 'pty-host:span-#', ms: 20, times: 201 },
  { do: 'stop' },
  { do: 'own', label: 'nobody-counts', ms: 500 },
  { do: 'report' },
  { do: 'start' },
  { do: 'turn', lateMs: 80 },
  { do: 'own', label: 'after-a-restart', ms: 20 },
  { do: 'report' },
];

export default {
  'lag-monitor': { call: lagRun, inputs: [[steps]] },
};
