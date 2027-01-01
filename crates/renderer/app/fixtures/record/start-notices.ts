/** What the app says after it started: that it crashed before, or that it draws without the graphics card. */
import type { CrashNotice } from '../../../../../src/shared/types';
import { formatClockTime } from '../../../../../src/renderer/lib/datetime';
import { useToastStore } from '../../../../../src/renderer/stores/toast-store';
import { crashNoticeToast, showWaitingCrashNotice } from '../../../../../src/renderer/utils/crash-notice';
import { resolveGpuNotice } from '../../../../../src/renderer/utils/gpu-notice';
import { each, pairs } from '../../../utils/board/fixtures/record/helpers';

const crashes: [CrashNotice, string][] = [
  [{ kind: 'window', crashedAt: '2026-11-23T15:42:00.000Z' }, '2026-11-23T16:00:00.000Z'], [{ kind: 'app', crashedAt: null }, '2026-11-23T16:00:00.000Z'],
  ...['2026-11-23T15:42:00.000Z', '2026-11-22T18:20:00.000Z', '2026-11-23T04:59:59.999Z', '2026-11-23T05:00:00.000Z', '2026-11-22T15:00:00.000Z', '2026-11-22T14:59:59.000Z', '2025-11-23T15:42:00.000Z', 'not a time', '']
    .map((crashedAt): [CrashNotice, string] => [{ kind: 'app', crashedAt }, '2026-11-23T14:00:00.000Z']),
];
/** The clock text is another task's, so it stands here as `CLOCK`. */
function crashToast(notice: CrashNotice, now: string) {
  const toast = crashNoticeToast(notice, new Date(now));
  const clock = notice.crashedAt ? formatClockTime(notice.crashedAt, new Date(now)) : '';
  return { ...toast, message: clock ? toast.message?.replace(clock, 'CLOCK') : toast.message };
}

export default {
  'crash-notice-toast': { call: crashToast, inputs: crashes, timeZone: 'America/New_York' },
  'crash-notice-toast-tokyo': { call: crashToast, inputs: crashes, timeZone: 'Asia/Tokyo' },
  'show-waiting-crash-notice': {
    call: async (answer: CrashNotice | null | string) => {
      const shown: unknown[] = [];
      const store = useToastStore.getState();
      const { addToast } = store;
      const { warn } = console;
      console.warn = () => {};
      Object.assign(store, { addToast: (toast: { title: string }) => { shown.push(toast.title); return 'toast'; } });
      const { electronAPI } = window;
      Object.assign(window, { electronAPI: { crashNotice: { take: async () => { if (typeof answer === 'string') throw new Error(answer); return answer; } } } });
      try {
        await showWaitingCrashNotice();
      } finally {
        Object.assign(window, { electronAPI });
        Object.assign(store, { addToast });
        console.warn = warn;
      }
      return shown;
    },
    inputs: each([null, { kind: 'window', crashedAt: null } as CrashNotice, 'channel gone']),
  },

  'resolve-gpu-notice': {
    call: resolveGpuNotice,
    inputs: each([null, undefined, ...pairs([true, false], [true, false]).map(([softwareRendering, noticePending]) => ({ softwareRendering, webglAvailable: true, webglFeatureStatus: 'enabled', noticePending }))]),
  },
};
