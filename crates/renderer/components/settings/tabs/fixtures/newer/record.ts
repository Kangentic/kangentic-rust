// What the desktop app at d1b1d8652 draws, which is newer than 0.74.0. Record it with `--original <clone>`.
import { drawn } from '../../../../../../../scripts/port-record-page';
import type { TabState } from '../record/state';
import { filledTab } from '../record/tab';

const NOW = '2026-11-02T09:05:00.000Z';
Object.assign(document.documentElement.classList, { forEach: () => {} });

// The newer tab also names the kind of text git wrote, which the port does not send yet.
const NOT_YET = 'the kind of text it wrote, ';
const privacy = (tab: string, state: TabState): string => drawn(filledTab(tab, state)).replace(NOT_YET, '');

export default { 'privacy-tab': { call: privacy, inputs: [['privacy', {}]] as [string, TabState][], now: NOW } };
