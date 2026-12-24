import agents from './record/agents';
import browser from './record/browser';
import commandTerminal from './record/command-terminal';
import config from './record/config';
import i18n from './record/i18n';
import terminal from './record/terminal';
import windows from './record/windows';

export default {
  ...agents,
  ...browser,
  ...commandTerminal,
  ...config,
  ...i18n,
  ...terminal,
  ...windows,
};
