import markdownDocument from './record/markdown-document';
import markdownNodes from './record/markdown-nodes';
import markdownPasteHtml from './record/markdown-paste-html';
import stripMarkdown from './record/strip-markdown';

export default {
  ...markdownDocument,
  ...markdownNodes,
  ...markdownPasteHtml,
  ...stripMarkdown,
};
