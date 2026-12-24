// What the originals draw first. tests/drawn/ asks the port the same.
import { drawn } from '../../../scripts/port-record-page';
import { plainTabs } from './record/plain-tabs';
import { agentTab } from './record/agent-tab';
import { configTabs } from './record/config-tabs';
import type { TabState } from './record/state';
import { filledTab } from './record/tab';

const tabs = (inputs: [string, TabState][]) => ({ call: (tab: string, state: TabState) => drawn(filledTab(tab, state)), inputs });

export default {
  'plain-tabs': tabs(plainTabs),
  'config-tabs': tabs(configTabs),
  'agent-tab': tabs(agentTab),
};
