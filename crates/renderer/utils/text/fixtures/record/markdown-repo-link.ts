import { anchorElementIds, resolveMarkdownHref, resolveRepoAssetPath } from '../../../../../../src/renderer/utils/markdown-repo-link';

const hrefs = [
  'README.de.md', './setup.md', '../../LICENSE', '/docs/index.md', '../outside.md', 'setup.md?plain=1#first-run', 'my%20notes.md#co-to-d%C4%9Bl%C3%A1', '#install', '#', '#%', '?a#b', '?a',
  'https://example.com/x', 'HTTPS://example.com', 'mailto:dev@example.com', '//example.com/x', 'javascript:alert(1)', 'file:///etc/passwd', 'C:/Windows/notepad.exe', 'a\\b\\..\\c.md', '%2e%2e/x',
  '%E0%A4%A', 'a//b/./c/', '..', '.', '/', ' x.md\n', 'a#b#c', 'a b:c', '1a:b', '\u212a:x', '/a%2Fb', '', null, undefined, 'data:image/png;base64,AAAA',
];
const files = ['README.md', 'docs/guide/README.md', '/abs//x.md'];
const inputs = hrefs.flatMap((href) => files.map((file) => [href, file]));

export default {
  'resolve-markdown-href': { call: resolveMarkdownHref, inputs },
  'resolve-repo-asset-path': { call: resolveRepoAssetPath, inputs },
  'anchor-element-ids': { call: anchorElementIds, inputs: [['install'], ['Install'], [''], ['\u0130\u03a3'], ['日本']] },
};
