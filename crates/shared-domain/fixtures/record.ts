import agents from './record/agents';
import browser from './record/browser';
import commandTerminal from './record/command-terminal';
import config from './record/config';
import i18n from './record/i18n';

export default {
  ...agents,
  ...browser,
  ...commandTerminal,
  ...config,
  ...i18n,
};
