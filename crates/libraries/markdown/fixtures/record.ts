import markdownDocument from './record/markdown-document';
import markdownPasteHtml from './record/markdown-paste-html';
import stripMarkdown from './record/strip-markdown';

export default {
  ...markdownDocument,
  ...markdownPasteHtml,
  ...stripMarkdown,
};
