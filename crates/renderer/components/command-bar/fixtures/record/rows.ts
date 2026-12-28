/** What the recordings and the walks start from. The page of the port reads this too, so nothing in it runs. */
import type { Session } from '../../../../../../src/shared/types';

export const terminal = (slot: number, change: Partial<Session> = {}): Session => ({
  id: `s${slot}`, taskId: `tag-${slot}`, projectId: 'p', pid: 100, status: 'running', shell: 'bash', cwd: '/work/p', startedAt: '2026-04-30T00:00:00Z', exitCode: null, resuming: false, agentSessionId: null,
  transient: true, commandTerminalSlot: `slot-${slot}`, commandTerminalBranch: 'main', ...change,
});
export const pair = (slot: number, change: { projectId?: string; sessionId?: string; branch?: string } = {}) => ({ projectId: 'p', slot: `slot-${slot}`, sessionId: `s${slot}`, branch: 'main', ...change });

/** What a scene starts from, and what a `state` step changes. */
export interface World {
  project?: string | null;
  sessions?: Session[];
  pairs?: ReturnType<typeof pair>[];
  open?: string[];
  held?: string[];
  guests?: string[];
  offscreen?: string[];
  /** The pages out of sight that an agent works in. */
  driven?: string[];
  crashed?: [string, string][];
  changes?: string[];
  shell?: string[];
  ratio?: Record<string, number>;
  isVisible?: boolean;
  /** The panel waits for terminals that come back. */
  opening?: boolean;
  poppedOut?: string[];
  config?: object;
  updates?: { launchChecked?: boolean; landing?: boolean; pageOpen?: boolean };
  usagePage?: boolean;
  activity?: Record<string, string>;
  /** The sessions whose agent has drawn something. */
  firstOutput?: string[];
  shortcuts?: object[];
  agents?: object[];
  /** A session to bring to the front. */
  reveal?: string;
  /** Prompts that wait for a terminal of their own. */
  launches?: string[];
}
