/** Scenarios for the stores that call few or no others. */
import type { Scenario, Part, Step } from './stage';
import { useAgentDriveStore } from '../../../../../../src/renderer/stores/agent-drive-store';
import { useAnnouncementsStore, selectUnreadAnnouncementCount } from '../../../../../../src/renderer/stores/announcements-store';
import { useLeftoverProcessesStore } from '../../../../../../src/renderer/stores/leftover-processes-store';
import { useMobileStore } from '../../../../../../src/renderer/stores/mobile-store';
import { usePopOutStore } from '../../../../../../src/renderer/stores/pop-out-store';
import { usePrSignInStore } from '../../../../../../src/renderer/stores/pr-sign-in-store';
import { useUpdaterStore } from '../../../../../../src/renderer/stores/updater-store';

export const smallStores: Record<string, Part> = {
  agentDrive: { store: useAgentDriveStore, ordered: ['driveReasons', 'userInterrupts'] },
  announcements: { store: useAnnouncementsStore, actions: { unread: selectUnreadAnnouncementCount as never } },
  leftoverProcesses: { store: useLeftoverProcessesStore, ordered: ['reports', 'reportToasts', 'stopStates'] },
  mobile: { store: useMobileStore },
  popOut: { store: usePopOutStore, sets: ['openInstanceKeys'] },
  prSignIn: { store: usePrSignInStore, ordered: ['missingByUrl', 'askInFlight'] },
  updater: { store: useUpdaterStore },
};

const agentDrive: Scenario[] = [
  {
    about: 'a pane is driven, and only a change is a change',
    steps: [
      { do: 'agentDrive.setAgentDriving', with: ['pane-1', true] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-1', true] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-2', true, 'signing in'] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-2', true, 'signing in'] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-2', true] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-1', true, 'lesen: größe 🙂'] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-2', false, 'dropped, for it ends'] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-2', false] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-2', true, null] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-1', true, ''] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-1', true, null] },
      { do: 'agentDrive.setAgentDriving', with: ['pane-3', false, 'never driven'] },
    ],
  },
  {
    about: 'the person takes over',
    steps: [
      { do: 'agentDrive.noteUserInterrupt', with: ['pane-1'] },
      { do: 'agentDrive.noteUserInterrupt', with: ['pane-2'] },
      { do: 'agentDrive.noteUserInterrupt', with: ['pane-1'] },
    ],
  },
];

const announcement = (id: string, readAt?: string) => ({
  announcement: { id, title: `News ${id}`, publishedAt: '2026-04-01T00:00:00.000Z', body: 'Text', links: [] },
  firstSeenAt: '2026-04-02T00:00:00.000Z',
  readAt: readAt ?? null,
});
const announcements: Scenario[] = [
  {
    about: 'the page opens, a row opens and is read',
    steps: [
      { do: 'announcements.loadHistory' },
      { answer: 'announcements.getHistory', value: [announcement('c'), announcement('b'), announcement('a', '2026-04-03T00:00:00.000Z')] },
      { do: 'announcements.togglePage' },
      { do: 'announcements.toggleExpanded', with: ['b'] },
      { answer: 'announcements.markRead' },
      { do: 'announcements.toggleExpanded', with: ['a'] },
      { fail: 'announcements.markRead' },
      { do: 'announcements.receiveHistory', with: [[announcement('a'), announcement('b')]] },
      { do: 'announcements.toggleExpanded', with: ['b'] },
      { do: 'announcements.receiveHistory', with: [[announcement('a'), announcement('b')]] },
      { do: 'announcements.toggleExpanded', with: ['b'] },
      { do: 'announcements.toggleExpanded', with: ['b'] },
      { do: 'announcements.togglePage' },
      { do: 'announcements.togglePage' },
      { do: 'announcements.markRead', with: ['not there'] },
      { do: 'announcements.receiveHistory', with: [[]] },
      { do: 'announcements.closePage' },
      { do: 'announcements.closePage' },
      { do: 'announcements.openPage' },
      { do: 'announcements.openPage' },
    ],
  },
  {
    about: 'the list cannot be read, and an empty one closes nothing',
    steps: [
      { do: 'announcements.loadHistory' },
      { fail: 'announcements.getHistory' },
      { do: 'announcements.receiveHistory', with: [[]] },
      { do: 'announcements.unread', with: [[]] },
      { do: 'announcements.unread', with: [[announcement('c'), announcement('b', '2026-04-03T00:00:00.000Z'), announcement('a')]] },
    ],
  },
];

const report = (id: string, processIds: string[] = [`${id}-process`]) => ({
  id,
  stoppingEnabled: true,
  processes: processIds.map((processId) => ({ id: processId, taskId: 'task-a', taskTitle: 'Fix login', pid: 48211, label: 'node (vite)', outcome: 'kept', reason: 'window', place: 'worktree' })),
  reportedAt: '2026-01-01T00:00:00.000Z',
});
const add = (id: string, toast?: string, processIds?: string[]): Step => ({ do: 'leftoverProcesses.addReport', with: [report(id, processIds), ...(toast ? [toast] : [])] });
const many = (count: number): Step[] => Array.from({ length: count }, (_, index) => add(`report-${index}`, index % 3 === 0 ? undefined : `toast-${index}`));
const leftoverProcesses: Scenario[] = [
  { about: 'twenty reports are kept', steps: [add('first', 'toast-first'), ...many(20), add('report-2', 'toast-again', ['other']), add('last')] },
  {
    about: 'the open report stays, with its toast and its stop',
    steps: [
      add('open', 'toast-open', ['process-open']),
      { do: 'leftoverProcesses.openReport', with: ['missing'] },
      { do: 'leftoverProcesses.openReport', with: ['open'] },
      { do: 'leftoverProcesses.stopProcess', with: ['process-open'] },
      ...many(21),
      { answer: 'leftoverProcesses.stop', value: 'stopped' },
      { do: 'leftoverProcesses.closeReport' },
      { do: 'leftoverProcesses.closeReport' },
      add('after', 'toast-after'),
      { do: 'leftoverProcesses.releaseToast', with: ['after'] },
      { do: 'leftoverProcesses.releaseToast', with: ['after'] },
    ],
  },
  {
    about: 'a stop is answered, fails, and is settled later',
    steps: [
      add('a', undefined, ['one', 'two', 'three']),
      { do: 'leftoverProcesses.stopProcess', with: ['one'] },
      { do: 'leftoverProcesses.settleStop', with: ['one', 'stopped'] },
      { answer: 'leftoverProcesses.stop', value: 'failed' },
      { do: 'leftoverProcesses.settleStop', with: ['one', 'stopped'] },
      { do: 'leftoverProcesses.settleStop', with: ['one', 'ended'] },
      { do: 'leftoverProcesses.settleStop', with: ['two', 'ended'] },
      { do: 'leftoverProcesses.stopProcess', with: ['two'] },
      { fail: 'leftoverProcesses.stop' },
      { do: 'leftoverProcesses.stopProcess', with: ['three'] },
      { do: 'leftoverProcesses.recheck', with: [['one', 'two', 'three', 'gone']] },
      { answer: 'leftoverProcesses.check', value: ['one', 'two', 'three', 'gone'] },
      { do: 'leftoverProcesses.recheck', with: [['one']] },
      { answer: 'leftoverProcesses.check', value: ['one'] },
      { do: 'leftoverProcesses.recheck', with: [['one']] },
      { answer: 'leftoverProcesses.check', value: [] },
      { do: 'leftoverProcesses.recheck', with: [['one']] },
      { fail: 'leftoverProcesses.check' },
      { do: 'leftoverProcesses.recheck', with: [[]] },
    ],
  },
  {
    about: 'a program ended that nobody stopped',
    steps: [
      add('a', undefined, ['one', 'two']),
      { do: 'leftoverProcesses.recheck', with: [['one', 'two']] },
      { answer: 'leftoverProcesses.check', value: ['two', 'one', 'two'] },
    ],
  },
  {
    about: 'the report is pushed out while the stop runs',
    steps: [
      add('target', 'toast-target', ['process-target']),
      { do: 'leftoverProcesses.stopProcess', with: ['process-target'] },
      { do: 'leftoverProcesses.stopProcess', with: ['process-target'] },
      ...many(20),
      { answer: 'leftoverProcesses.stop', value: 'stopped' },
      { fail: 'leftoverProcesses.stop' },
    ],
  },
];

const status = (pairedDeviceCount: number) => ({ enabled: true, secureStorageAvailable: true, identityFingerprint: null, relayUrl: 'wss://relay.example.com', pairedDeviceCount, pairingInProgress: false, relayState: 'idle' });
const phone = (deviceId: string) => ({ deviceId, displayName: 'Téléphone', capabilities: ['read-board'], accessLevel: 'custom', addedByDevRig: false, pairedAt: '2026-01-01T00:00:00.000Z', connectionState: 'idle', connectionStateSince: null });
const mobile: Scenario[] = [
  {
    about: 'an older answer never wins',
    steps: [
      { do: 'mobile.loadStatus' },
      { do: 'mobile.loadStatus' },
      { answer: 'mobile.getStatus', value: status(2), nth: 1 },
      { answer: 'mobile.getStatus', value: status(1) },
      { do: 'mobile.loadDevices' },
      { do: 'mobile.loadDevices' },
      { answer: 'mobile.listDevices', value: [phone('new')], nth: 1 },
      { answer: 'mobile.listDevices', value: [phone('old')] },
      { do: 'mobile.loadDevices' },
      { fail: 'mobile.listDevices', message: 'no relay' },
      { do: 'mobile.loadStatus' },
      { fail: 'mobile.getStatus', message: 'no relay' },
    ],
  },
  {
    about: 'a pairing goes through',
    steps: [
      { do: 'mobile.setPairingEnded', with: ['Timed out'] },
      { do: 'mobile.setPairingConfirmed', with: [{ deviceId: 'old', displayName: 'Old' }] },
      { do: 'mobile.setPairingSas', with: [{ digits: '000000', phoneStaticPublicKeyHex: 'stale' }] },
      { do: 'mobile.startPairing' },
      { answer: 'mobile.startPairing', value: { qrUri: 'kangentic-pair://mock', expiresAt: '2026-01-01T00:10:00.000Z' } },
      { answer: 'mobile.getStatus', value: status(0) },
      { do: 'mobile.setPairingSas', with: [{ digits: '111222', phoneStaticPublicKeyHex: 'abc' }] },
      { do: 'mobile.setPairingConfirmed', with: [{ deviceId: 'device-1', displayName: 'Pixel 10' }] },
      { do: 'mobile.clearPairingConfirmed' },
      { do: 'mobile.clearPairingConfirmed' },
      { do: 'mobile.setPairingEnded', with: ['Declined'] },
      { do: 'mobile.clearPairingEnded' },
      { do: 'mobile.setPairingSas', with: [{ digits: '1', phoneStaticPublicKeyHex: 'abc' }] },
      { do: 'mobile.clearPairingSas' },
    ],
  },
  {
    about: 'a pairing fails, and one is cancelled',
    steps: [
      { do: 'mobile.startPairing' },
      { fail: 'mobile.startPairing', message: 'relay unreachable' },
      { do: 'mobile.startPairing' },
      { answer: 'mobile.startPairing', value: { qrUri: 'kangentic-pair://mock', expiresAt: '2026-01-01T00:10:00.000Z' } },
      { fail: 'mobile.getStatus', message: 'gone' },
      { do: 'mobile.setPairingSas', with: [{ digits: '1', phoneStaticPublicKeyHex: 'abc' }] },
      { do: 'mobile.cancelPairing' },
      { answer: 'mobile.cancelPairing' },
      { answer: 'mobile.getStatus', value: status(0) },
      { do: 'mobile.cancelPairing' },
      { fail: 'mobile.cancelPairing', message: 'gone' },
    ],
  },
  {
    about: 'a phone is removed, renamed and allowed less',
    steps: [
      { do: 'mobile.revokeDevice', with: ['device-1'] },
      { answer: 'mobile.revokeDevice' },
      { answer: 'mobile.getStatus', value: status(0) },
      { answer: 'mobile.listDevices', value: [] },
      { do: 'mobile.revokeDevice', with: ['device-1'] },
      { answer: 'mobile.revokeDevice' },
      { fail: 'mobile.listDevices', message: 'gone' },
      { answer: 'mobile.getStatus', value: status(4) },
      { do: 'mobile.revokeDevice', with: ['device-1'] },
      { fail: 'mobile.revokeDevice', message: 'gone' },
      { do: 'mobile.renameDevice', with: ['device-1', 'Handy 📱'] },
      { answer: 'mobile.renameDevice' },
      { answer: 'mobile.listDevices', value: [phone('device-1')] },
      { do: 'mobile.renameDevice', with: ['device-1', ''] },
      { fail: 'mobile.renameDevice', message: 'empty' },
      { do: 'mobile.setDeviceCapabilities', with: ['device-1', ['read-stream', 'move-task']] },
      { answer: 'mobile.setDeviceCapabilities' },
      { answer: 'mobile.listDevices', value: [phone('device-1')] },
      { do: 'mobile.setDeviceCapabilities', with: ['device-1', []] },
      { fail: 'mobile.setDeviceCapabilities', message: 'unknown phone' },
    ],
  },
];

const popOut: Scenario[] = [
  {
    about: 'windows of their own open and close',
    steps: [
      { do: 'popOut.loadOpen' },
      { answer: 'popOut.listOpen', value: ['stats', 'workflows', 'stats'] },
      { do: 'popOut.isOpen', with: ['workflows', {}] },
      { do: 'popOut.isOpen', with: ['stats', {}] },
      { do: 'popOut.isOpen', with: ['task-detail', { taskId: 'task-1', projectId: 'project-1', taskDisplayId: 1, taskTitle: 'Fix login' }] },
      { do: 'popOut.setOpen', with: [['task-detail:project-1:task-1']] },
      { do: 'popOut.isOpen', with: ['task-detail', { taskId: 'task-1', projectId: 'project-1', taskDisplayId: 1, taskTitle: 'Fix login' }] },
      { do: 'popOut.setOpen', with: [[]] },
      { do: 'popOut.setOpen', with: [[]] },
      { do: 'popOut.loadOpen' },
      { fail: 'popOut.listOpen' },
    ],
  },
];

const link = (number: number) => `https://bitbucket.org/ws/repo/pull-requests/${number}`;
const links = Array.from({ length: 1003 }, (_, index) => link(index + 1));
const prSignIn: Scenario[] = [
  {
    about: 'links are asked once, together',
    steps: [
      { do: 'prSignIn.request', with: [''] },
      { do: 'prSignIn.requestAll', with: [[link(1), link(2), link(1)]] },
      { do: 'prSignIn.request', with: [link(1)] },
      { do: 'prSignIn.recheck', with: [link(1)] },
      { do: 'prSignIn.recheck', with: [''] },
      { answer: 'git.prSignInsMissing', value: { [link(1)]: 'Bitbucket', [link(9)]: 'Bitbucket' } },
      { do: 'prSignIn.request', with: [link(2)] },
      { do: 'prSignIn.loadSignIns' },
      { answer: 'git.prSignInsMissing', value: { [link(1)]: 'Bitbucket' } },
      { do: 'prSignIn.recheck', with: [link(2)] },
      { answer: 'git.prSignInsMissing', value: { [link(2)]: 'Bitbucket' } },
    ],
  },
  {
    about: 'a failed question leaves the link open',
    steps: [
      { do: 'prSignIn.loadSignIns' },
      { do: 'prSignIn.request', with: [link(1)] },
      { fail: 'git.prSignInsMissing' },
      { do: 'prSignIn.request', with: [link(1)] },
      { answer: 'git.prSignInsMissing', value: {} },
    ],
  },
  {
    about: 'a slow answer never wins over a newer one',
    steps: [
      { do: 'prSignIn.requestAll', with: [[link(1), link(2)]] },
      { answer: 'git.prSignInsMissing', value: {} },
      { do: 'prSignIn.recheck', with: [link(1)] },
      { do: 'prSignIn.loadSignIns' },
      { answer: 'git.prSignInsMissing', value: { [link(1)]: 'Bitbucket' }, nth: 1 },
      { answer: 'git.prSignInsMissing', value: { [link(1)]: null } },
    ],
  },
  {
    about: 'more links than one question holds',
    start: { prSignIn: { missingByUrl: Object.fromEntries(links.map((url) => [url, null])) } },
    steps: [
      { do: 'prSignIn.loadSignIns' },
      { answer: 'git.prSignInsMissing', value: { [link(1003)]: 'Bitbucket' }, nth: 2 },
      { fail: 'git.prSignInsMissing' },
      { answer: 'git.prSignInsMissing', value: {} },
    ],
  },
];
smallStores.prSignIn.actions = {
  requestAll: ((urls: string[]) => { for (const url of urls) usePrSignInStore.getState().request(url); }) as never,
};

const ready = (version: string) => ({ phase: 'ready', version, passwordRequired: false, supported: true });
const releases = ['0.66.0', '0.65.0'].map((version) => ({ version, publishedAt: '2026-11-30T00:00:00Z', body: '' }));
const updater: Scenario[] = [
  {
    about: 'the start of the app opens the page once',
    steps: [
      { do: 'updater.finishLaunchCheck', with: [{ landing: true, previousVersion: '0.63.0', runningVersion: '0.66.0' }] },
      { do: 'updater.closePage' },
      { do: 'updater.closePage' },
      { do: 'updater.endLanding' },
      { do: 'updater.finishLaunchCheck', with: [{ landing: true, previousVersion: '0.63.0', runningVersion: '0.66.0' }] },
    ],
  },
  { about: 'the start of the app opens nothing', steps: [{ do: 'updater.finishLaunchCheck', with: [{ landing: false, previousVersion: '0.66.0', runningVersion: '0.66.0' }] }] },
  {
    about: 'the releases load, and again once for a version they lack',
    steps: [
      { do: 'updater.loadStatus' },
      { answer: 'updater.getStatus', value: ready('0.66.0') },
      { do: 'updater.loadHistory' },
      { do: 'updater.loadHistory' },
      { do: 'updater.receiveStatus', with: [ready('0.65.0')] },
      { answer: 'updater.getReleaseHistory', value: { ok: true, releases } },
      { do: 'updater.loadHistory' },
      { do: 'updater.receiveStatus', with: [ready('0.66.0')] },
      { do: 'updater.receiveStatus', with: [{ phase: 'checking', passwordRequired: false, supported: true }] },
      { do: 'updater.receiveStatus', with: [ready('0.67.0')] },
      { do: 'updater.loadHistory' },
      { answer: 'updater.getReleaseHistory', value: { ok: true, releases } },
      { do: 'updater.receiveStatus', with: [ready('0.67.0')] },
      { do: 'updater.openPage' },
      { do: 'updater.receiveStatus', with: [ready('0.68.0')] },
    ],
  },
  {
    about: 'a newer version comes while the releases load',
    steps: [
      { do: 'updater.loadHistory' },
      { do: 'updater.receiveStatus', with: [ready('0.67.0')] },
      { answer: 'updater.getReleaseHistory', value: { ok: true, releases } },
      { do: 'updater.loadHistory' },
      { do: 'updater.receiveStatus', with: [ready('0.68.0')] },
      { fail: 'updater.getReleaseHistory' },
    ],
  },
  {
    about: 'the releases cannot be loaded',
    steps: [
      { do: 'updater.loadStatus' },
      { fail: 'updater.getStatus' },
      { do: 'updater.loadHistory' },
      { answer: 'updater.getReleaseHistory', value: { ok: false } },
      { do: 'updater.togglePage' },
      { do: 'updater.loadHistory' },
      { fail: 'updater.getReleaseHistory' },
      { do: 'updater.receiveStatus', with: [{ phase: 'idle', passwordRequired: false, supported: false }] },
      { do: 'updater.togglePage' },
      { do: 'updater.receiveStatus', with: [ready('0.67.0')] },
    ],
  },
  {
    about: 'a check, a restart and its end',
    steps: [
      { do: 'updater.checkNow' },
      { do: 'updater.checkNow' },
      { answer: 'updater.checkForUpdate' },
      { do: 'updater.checkNow' },
      { fail: 'updater.checkForUpdate' },
      { do: 'updater.restartToUpdate' },
      { answer: 'updater.installUpdate', value: 'restarting' },
      { do: 'updater.restartToUpdate' },
      { fail: 'updater.installUpdate' },
      { do: 'updater.cancelRestart' },
      { fail: 'updater.cancelInstall' },
      { do: 'updater.toggleExpanded', with: ['0.65.0'] },
      { do: 'updater.toggleExpanded', with: ['0.64.0'] },
      { do: 'updater.toggleExpanded', with: ['0.65.0'] },
      { do: 'updater.setNewUpdateToastId', with: ['toast-1'] },
      { do: 'updater.setNewUpdateToastId', with: [null] },
    ],
  },
  {
    about: 'the releases cannot be loaded for a version that is told again',
    steps: [
      { do: 'updater.receiveStatus', with: [ready('0.67.0')] },
      { do: 'updater.loadHistory' },
      { fail: 'updater.getReleaseHistory' },
      { do: 'updater.receiveStatus', with: [ready('0.67.0')] },
    ],
  },
];

export const smallScenarios = { 'agent-drive': agentDrive, announcements, 'leftover-processes': leftoverProcesses, mobile, 'pop-out': popOut, 'pr-sign-in': prSignIn, updater };
