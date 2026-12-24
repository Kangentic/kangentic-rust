import './record/page';
import markdownDocument from './record/markdown-document';
import markdownEditing from './record/markdown-editing';
import markdownPasteHtml from './record/markdown-paste-html';
import markdownRepoLink from './record/markdown-repo-link';
import stripMarkdown from './record/strip-markdown';
import terminalLinks from './record/terminal-links';
import terminalState from './record/terminal-state';
import terminalText from './record/terminal-text';
import tooltip from './record/tooltip';

export default {
  ...markdownDocument,
  ...markdownEditing,
  ...markdownPasteHtml,
  ...markdownRepoLink,
  ...stripMarkdown,
  ...terminalLinks,
  ...terminalState,
  ...terminalText,
  ...tooltip,
};
