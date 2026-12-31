/**
 * The calls of each tool, summed over several runs. A copy of the app's own.
 * `tests/unit/port-demo-parts.test.ts` holds it equal to the original.
 */

import type { PerToolStat } from './row-types';

/** The fields a row may not have, each summed only when some row has it. */
const OPTIONAL_SUMMED_FIELDS = ['waitedCount', 'costUsd', 'inputTokens', 'outputTokens', 'resultTokens'] as const;

/** Sorted by call count, most first, ties by tool name. */
export function mergeToolBreakdowns(groups: PerToolStat[][]): PerToolStat[] {
  const byTool = new Map<string, PerToolStat>();
  for (const rows of groups) {
    for (const row of rows) {
      const merged = byTool.get(row.toolName);
      if (!merged) {
        byTool.set(row.toolName, { ...row });
        continue;
      }
      merged.callCount += row.callCount;
      merged.interruptedCount += row.interruptedCount;
      merged.totalDurationMs += row.totalDurationMs;
      for (const field of OPTIONAL_SUMMED_FIELDS) {
        const value = row[field];
        if (value === undefined) continue;
        merged[field] = (merged[field] ?? 0) + value;
      }
    }
  }
  const mergedRows = Array.from(byTool.values());
  mergedRows.sort((left, right) => (right.callCount - left.callCount) || left.toolName.localeCompare(right.toolName));
  return mergedRows;
}
