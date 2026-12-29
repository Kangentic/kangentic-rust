/**
 * Small shapes the sample install's rows have: a pull request's checks, a project on a host, and the
 * calls of one tool. Types only, taken over from the app.
 */

export interface ProjectRemote {
  hostId: string;
  /** An absolute folder on the host. */
  path: string;
}

export type SshHostConnectionState = 'connecting' | 'connected' | 'reconnecting' | 'unreachable' | 'stopped';

export interface PRCheck {
  id: string;
  name: string;
  group: string | null;
  url: string;
  status: 'passed' | 'failed' | 'pending' | 'skipped';
  hasLog: boolean;
}

export interface PRChecks {
  checks: PRCheck[];
  checksPageUrl: string | null;
  signInRequired?: { host: string };
}

export interface PerToolStat {
  toolName: string;
  callCount: number;
  /**
   * Sum of (ToolEnd.ts - matching ToolStart.ts) over paired calls that did not
   * wait on the user. A call that paused for an answer or an approval is left
   * out (see `waitedCount`), so this is the tools' own run time.
   */
  totalDurationMs: number;
  /** Count of `interrupted` events (PostToolUseFailure). Subset of pairs that did not finish cleanly. */
  interruptedCount: number;
  /**
   * Optional - calls that paused for the user's answer or approval, a subset of
   * `callCount + interruptedCount`. Their time is not in `totalDurationMs`,
   * because nothing marks the moment the user answers. A call is credited with
   * a wait the way the activity engine credits a permission prompt: to the most
   * recently started call still running. Unset when no call waited, and on rows
   * saved before waits were tracked.
   */
  waitedCount?: number;
  /**
   * Optional - reserved for adapters that report REAL per-tool cost and token
   * usage. Never an estimate: the table labels these In/Out, which on a tool
   * row reads as the model's input and output.
   */
  costUsd?: number;
  inputTokens?: number;
  outputTokens?: number;
  /**
   * Optional ESTIMATE of the tokens this tool's results added to the main
   * conversation's context, summed over its calls, from the size of each
   * result in the agent's transcript. Not billed tokens, and subagent calls are
   * not counted. Adapters without a transcript leave it unset.
   */
  resultTokens?: number;
}
