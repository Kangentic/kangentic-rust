import './record/page';
import icons from './record/icons';
import markdownEditing from './record/markdown-editing';
import markdownRepoLink from './record/markdown-repo-link';
import screenState from './record/screen-state';
import screenText from './record/screen-text';
import terminalLinks from './record/terminal-links';
import terminalState from './record/terminal-state';
import terminalText from './record/terminal-text';
import tooltip from './record/tooltip';

export default {
  ...icons,
  ...markdownEditing,
  ...markdownRepoLink,
  ...screenState,
  ...screenText,
  ...terminalLinks,
  ...terminalState,
  ...terminalText,
  ...tooltip,
};
