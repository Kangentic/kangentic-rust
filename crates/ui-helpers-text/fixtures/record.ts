import './record/page';
import icons from './record/icons';
import markdownDocument from './record/markdown-document';
import markdownEditing from './record/markdown-editing';
import markdownPasteHtml from './record/markdown-paste-html';
import markdownRepoLink from './record/markdown-repo-link';
import screenState from './record/screen-state';
import screenText from './record/screen-text';
import stripMarkdown from './record/strip-markdown';
import terminalLinks from './record/terminal-links';
import terminalState from './record/terminal-state';
import terminalText from './record/terminal-text';
import tooltip from './record/tooltip';

export default {
  ...icons,
  ...markdownDocument,
  ...markdownEditing,
  ...markdownPasteHtml,
  ...markdownRepoLink,
  ...screenState,
  ...screenText,
  ...stripMarkdown,
  ...terminalLinks,
  ...terminalState,
  ...terminalText,
  ...tooltip,
};
