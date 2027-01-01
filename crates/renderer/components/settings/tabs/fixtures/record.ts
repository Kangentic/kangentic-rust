// What the originals draw first. tests/drawn/ asks the port the same.
import { drawn } from '../../../../../../scripts/port-record-page';
import { accountCards } from './record/account-cards';
import { plainTabs } from './record/plain-tabs';
import { agentTab } from './record/agent-tab';
import { configTabs } from './record/config-tabs';
import { lookTabs } from './record/look-tabs';
import { noticeTabs } from './record/notice-tabs';
import { listTabs } from './record/list-tabs';
import { accountTabs } from './record/account-tabs';
import { dictationInfo, dictationTab } from './record/dictation-tab';
import { mobileTab } from './record/mobile-tab';
import { sshTab } from './record/ssh-tab';
import { indexSources } from './record/index-sources';
import { permissionLabels } from './record/permission-labels';
import type { TabState } from './record/state';
import { filledTab } from './record/tab';

// The age of a change is told from now, and a date of this year is drawn without its year. The tests take the same moment.
const NOW = '2026-11-02T09:05:00.000Z';

const tabs = (inputs: [string, TabState][]) => ({ call: (tab: string, state: TabState) => drawn(filledTab(tab, state)), inputs, now: NOW });

// The original paints the theme on the page, and the page of the recorder has no list of classes to go through.
Object.assign(document.documentElement.classList, { forEach: () => {} });

export default {
  'plain-tabs': tabs(plainTabs),
  'config-tabs': tabs(configTabs),
  'agent-tab': tabs(agentTab),
  'look-tabs': tabs(lookTabs),
  'notice-tabs': tabs(noticeTabs),
  'list-tabs': tabs(listTabs),
  'account-tabs': tabs(accountTabs),
  'dictation-tab': tabs(dictationTab),
  'dictation-info': dictationInfo,
  'mobile-tab': tabs(mobileTab),
  'ssh-tab': tabs(sshTab),
  'index-sources': indexSources,
  'permission-labels': permissionLabels,
  ...accountCards,
};
