// Runs the original driver against a page made of a script, and writes down every command it sent.
//
// A scenario is plain data, so the Rust test (tests/driver/scenario.rs) plays the same one on the port.
import { mock } from 'node:test';
import type { WebContents } from 'electron';
import { AmbiguousSelectorError } from '../../../../../src/main/browser/cdp/ambiguous-selector';
import { boundedEvaluate } from '../../../../../src/main/browser/cdp/bounded-evaluate';
import * as driver from '../../../../../src/main/browser/cdp/cdp';
import { runWithDriveTier } from '../../../../../src/main/browser/cdp/drive-tier-context';
import { pageReadDeadline } from '../../../../../src/main/browser/cdp/page-read';
import { describeViewportCapture, readPageCaptureState, readSettledPageState, type GuestCaptureSurface } from '../../../../../src/main/browser/cdp/screenshot';

type Json = null | boolean | number | string | Json[] | { [key: string]: Json | undefined };

/** How the page answers a command. The first rule that matches and has turns left wins. */
export interface ReplyRule {
  /** A method, or `session:method` for one frame's. */
  on: string;
  /** `value` when none is given, and `{}` for that. */
  value?: Json;
  refuse?: string;
  never?: boolean;
  afterMs?: number;
  /** How many commands it answers. Every one when missing. */
  times?: number;
}

export type Step =
  | { call: string; args?: Json[]; tier?: 'observe' | 'interact' | 'navigate' | 'eval' }
  | { emit: string; params: Json; session?: string }
  /** The connection ends from the other side. */
  | { drop: true }
  | { destroy: true }
  | { refuseAttach: boolean }
  /** Whether the window around the pane holds the keyboard. */
  | { hostHasKeyboard: boolean }
  | { advance: number }
  | { read: string[] };

export interface Scenario {
  replies?: ReplyRule[];
  /** The zoom the browser reports for the page. 1 when missing. */
  zoom?: number;
  steps: Step[];
}

const START = Date.parse('2026-01-01T00:00:00.000Z');

type Call = (webContents: WebContents, ...args: never[]) => unknown;

/** The key pair kangentic_browser_type sends to clear a field. */
async function pressBackspace(webContents: WebContents): Promise<void> {
  await driver.dispatchKeyEvent(webContents, { type: 'keyDown', key: 'Backspace', code: 'Backspace', windowsVirtualKeyCode: 8 });
  await driver.dispatchKeyEvent(webContents, { type: 'keyUp', key: 'Backspace', code: 'Backspace', windowsVirtualKeyCode: 8 });
}

/** One element read twice, as the inspection bridge does. */
async function readTwice(webContents: WebContents, selector: string): Promise<object> {
  const nodeId = (await driver.resolveSelectorPublic(webContents, selector)) as number;
  return { html: await driver.getOuterHtmlByNodeId(webContents, nodeId), box: await driver.getBoundingBoxByNodeId(webContents, nodeId) ?? null };
}

/** The page's state for a plan, inside one round's limit when `isLimited`. */
const settledPageState = (webContents: WebContents, surface: GuestCaptureSurface | null, isLimited: boolean): Promise<unknown> =>
  readSettledPageState(webContents, surface, isLimited ? pageReadDeadline() : undefined);

const calls = { ...driver, boundedEvaluate, pressBackspace, readTwice, readPageCaptureState, settledPageState, describeViewportCapture } as unknown as Record<string, Call>;

/** An error as the tools read it. */
const failure = (error: Error): object => ({
  error: error.message,
  ...(error instanceof AmbiguousSelectorError ? { selector: error.selector, total: error.total, candidates: error.candidates } : {}),
});

const reads: Record<string, (webContents: WebContents) => unknown> = {
  attached: driver.isDebuggerAttached,
  console: driver.getConsoleEntries,
  dialogs: driver.getDialogEntries,
  dialogResponse: driver.getDialogResponse,
  network: driver.getNetworkEntries,
  throttle: driver.getThrottleState,
  metrics: driver.getDeviceMetrics,
  authenticator: driver.hasVirtualAuthenticator,
};

const drain = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

export async function play(scenario: Scenario): Promise<object> {
  mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: START });
  try {
    const at = (): number => Date.now() - START;
    const commands: object[] = [];
    const settled: object[] = [];
    const readings: object[] = [];
    const rules = (scenario.replies ?? []).map((rule) => ({ ...rule, left: rule.times ?? Number.POSITIVE_INFINITY }));
    const listeners: { event: string; listener: (...args: unknown[]) => void }[] = [];
    let connected = false;
    let destroyed = false;
    let refusesAttach = false;
    let hostHasKeyboard = false;

    const emit = (event: string, ...args: unknown[]): void => {
      for (const entry of listeners.filter((candidate) => candidate.event === event)) entry.listener({}, ...args);
    };
    const drop = (): void => {
      if (!connected) return;
      connected = false;
      emit('detach', 'target closed');
    };
    const answer = async (session: string, method: string): Promise<unknown> => {
      const rule = rules.find((candidate) => candidate.left > 0 && (candidate.on === method || candidate.on === `${session}:${method}`));
      if (!rule) return {};
      rule.left -= 1;
      if (rule.never) return new Promise(() => {});
      if (rule.afterMs !== undefined) await new Promise((resolve) => setTimeout(resolve, rule.afterMs));
      if (rule.refuse !== undefined) throw new Error(rule.refuse);
      return rule.value ?? {};
    };
    const webContents = {
      isDestroyed: () => destroyed,
      getZoomFactor: () => scenario.zoom ?? 1,
      hostWebContents: {
        isDestroyed: () => false,
        mainFrame: { frameTreeNodeId: 1 },
        get focusedFrame() { return { frameTreeNodeId: hostHasKeyboard ? 1 : 2, parent: null }; },
      },
      debugger: {
        attach: () => {
          if (refusesAttach) throw new Error('Another debugger is already attached');
          connected = true;
        },
        detach: drop,
        on: (event: string, listener: (...args: unknown[]) => void) => { listeners.push({ event, listener }); },
        removeListener: (event: string, listener: (...args: unknown[]) => void) => {
          const index = listeners.findIndex((entry) => entry.event === event && entry.listener === listener);
          if (index >= 0) listeners.splice(index, 1);
        },
        sendCommand: (method: string, params?: Json, session = '') => {
          if (!connected) return Promise.reject(new Error('No target available'));
          commands.push({ at: at(), session, method, params });
          return answer(session, method);
        },
      },
    } as unknown as WebContents;

    for (const step of scenario.steps) {
      if ('call' in step) {
        const index = settled.push({ pending: true }) - 1;
        const run = (): unknown => calls[step.call](webContents, ...((step.args ?? []) as never[]));
        const settle = (outcome: object): void => { settled[index] = { at: at(), ...outcome }; };
        try {
          const result = step.tier ? runWithDriveTier(step.tier, async () => run()) : run();
          Promise.resolve(result).then(
            (value) => settle({ value: value === undefined ? null : value }),
            (error: Error) => settle(failure(error)),
          );
        } catch (error) {
          settle(failure(error as Error));
        }
      } else if ('emit' in step) {
        emit('message', step.emit, step.params, step.session ?? '');
      } else if ('drop' in step) {
        drop();
      } else if ('destroy' in step) {
        destroyed = true;
      } else if ('refuseAttach' in step) {
        refusesAttach = step.refuseAttach;
      } else if ('hostHasKeyboard' in step) {
        hostHasKeyboard = step.hostHasKeyboard;
      } else if ('advance' in step) {
        for (let elapsed = 0; elapsed < step.advance; elapsed += 1) {
          await drain();
          mock.timers.tick(1);
        }
      } else {
        // A copy, because the original hands out its own entries and changes them later.
        for (const name of step.read) readings.push({ at: at(), [name]: structuredClone(reads[name](webContents)) });
      }
      await drain();
    }
    return { commands, settled, readings };
  } finally {
    mock.timers.reset();
  }
}
