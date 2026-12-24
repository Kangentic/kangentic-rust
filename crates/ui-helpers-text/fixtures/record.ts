import markdownDocument from './record/markdown-document';
import markdownEditing from './record/markdown-editing';
import markdownPasteHtml from './record/markdown-paste-html';
import markdownRepoLink from './record/markdown-repo-link';
import stripMarkdown from './record/strip-markdown';

export default {
  ...markdownDocument,
  ...markdownEditing,
  ...markdownPasteHtml,
  ...markdownRepoLink,
  ...stripMarkdown,
};
