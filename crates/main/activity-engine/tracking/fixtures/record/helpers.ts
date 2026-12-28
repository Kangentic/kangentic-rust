import type { RateLimitWindow, SessionEvent, SessionUsage } from '../../../../../../src/shared/types';

/** One call of a script: the method's name, then its arguments. */
export type Step = [string, ...unknown[]];

/** Numbers that look random and are the same in every run. */
export class Dice {
  constructor(private state: number) {}

  next(): number {
    this.state = (this.state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(this.state ^ (this.state >>> 15), 1 | this.state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  }

  below(limit: number): number {
    return Math.floor(this.next() * limit);
  }

  pick<T>(values: readonly T[]): T {
    return values[this.below(values.length)];
  }

  chance(probability: number): boolean {
    return this.next() < probability;
  }
}

/** `count` inputs of one argument each, made by `make` from dice of their own. */
export function rolled<T>(count: number, make: (dice: Dice) => T): Array<[T]> {
  return Array.from({ length: count }, (_, index) => [make(new Dice(index + 1))]);
}

/** A script of `count` steps. */
export const steps = (count: number, step: (dice: Dice, index: number) => Step) => (
  (dice: Dice): Step[] => Array.from({ length: count }, (_, index) => step(dice, index))
);

/** Calls each step on `target` in order and returns what each one answered, `undefined` as `null`. */
export function drive(target: object, steps: Step[]): unknown[] {
  return steps.map(([method, ...values]) => {
    const answer = (target as Record<string, (...values: unknown[]) => unknown>)[method](...values);
    return answer === undefined ? null : structuredClone(answer);
  });
}

export function event(type: string, fields: Partial<SessionEvent> = {}, ts = 0): SessionEvent {
  return { ts, type, ...fields } as SessionEvent;
}

export function usage(fields: Partial<SessionUsage> = {}): SessionUsage {
  const { contextWindow, cost, model, ...rest } = fields;
  return {
    contextWindow: contextWindow ?? {
      usedPercentage: 0, usedTokens: 0, cacheTokens: 0, totalInputTokens: 0, totalOutputTokens: 0, contextWindowSize: 0,
    },
    cost: cost ?? { totalCostUsd: 0, totalDurationMs: 0 },
    model: model ?? { id: 'claude-opus-4-8', displayName: 'Opus 4.8' },
    ...rest,
  };
}

// The original spreads one object over another, so the order of its keys depends on what came first. The
// port's types have one fixed order. The accounts' table keeps the windows as JSON, and reads them back
// by name.

export function orderedWindow(window: RateLimitWindow): RateLimitWindow {
  const { id, label, iconKind, usedPercentage, resetsAt, agent, accountId, windowDurationSeconds, generation } = window;
  return { id, label, iconKind, usedPercentage, resetsAt, agent, accountId, windowDurationSeconds, generation };
}

export function orderedUsage(held: SessionUsage): SessionUsage {
  const { usedPercentage, usedTokens, cacheTokens, totalInputTokens, totalOutputTokens, contextWindowSize } = held.contextWindow;
  const { id, displayName, effort, reportedByAgent } = held.model;
  return {
    contextWindow: { usedPercentage, usedTokens, cacheTokens, totalInputTokens, totalOutputTokens, contextWindowSize },
    cost: held.cost,
    model: { id, displayName, effort, reportedByAgent },
    sessionId: held.sessionId,
    transcriptPath: held.transcriptPath,
    rateLimits: held.rateLimits?.map(orderedWindow),
    toolCallCount: held.toolCallCount,
    firstCaptureSessionId: held.firstCaptureSessionId,
  };
}
