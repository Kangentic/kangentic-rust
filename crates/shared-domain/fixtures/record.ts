import agents from './record/agents';
import browser from './record/browser';
import commandTerminal from './record/command-terminal';
import config from './record/config';
import conversation from './record/conversation';
import git from './record/git';
import i18n from './record/i18n';
import links from './record/links';
import terminal from './record/terminal';
import windows from './record/windows';

export default {
  ...agents,
  ...browser,
  ...commandTerminal,
  ...config,
  ...conversation,
  ...git,
  ...i18n,
  ...links,
  ...terminal,
  ...windows,
};
