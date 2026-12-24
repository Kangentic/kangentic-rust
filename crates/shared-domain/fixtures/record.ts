import agents from './record/agents';
import browser from './record/browser';
import commandTerminal from './record/command-terminal';
import config from './record/config';
import conversation from './record/conversation';
import git from './record/git';
import i18n from './record/i18n';
import links from './record/links';
import sessions from './record/sessions';
import terminal from './record/terminal';
import windows from './record/windows';
import workflows from './record/workflows';

export default {
  ...agents,
  ...browser,
  ...commandTerminal,
  ...config,
  ...conversation,
  ...git,
  ...i18n,
  ...links,
  ...sessions,
  ...terminal,
  ...windows,
  ...workflows,
};
