import { stripMarkdown } from '../../../../../src/renderer/utils/strip-markdown';
import { randomTexts, type Random } from './random';

const link = '<https://a.example/a_b_c>';
/** More with `PORT_SAMPLES=5000` in the environment. Record again without it before a commit. */
const samples = Number(process.env.PORT_SAMPLES ?? 250);
const written = [
  '', 'plain', '# Title #', '#', '# \n- a', '   ## a ## b ##\nnext', '#######x', '\n# a', '#\ta', '# a\u2028b', 'a # b\n#c', '# #', '# ##\nnext', '# # a', '#  #  ', '# a #', '# a#', '# abc##\n## d#', '#\n# a\n#\n\n# b', '#\n# #\nb',
  '**bold** and *it* and __b__ and _i_', 'snake_case_name _x_y _a_ b_', '***x***', '___x', 'a ____b c', '_a__ _b_', '*a*b*c*', '* a *b*', '**', '****', '_____', '**a*',
  '- a\n+ b\n* c\n12. d\n  - e', '-\n\n- a', '1.a', '- [ ] open\n- [x] done', '---', '- - -\n\n\na', ' ***\na', 'a\n===\nb\n---',
  '===', '--  ', '~~gone~~ ~x~', '~~~\ncode\n~~~', '~~~js\nx', '```js\n const a = 1; \n```\nafter', '```\nopen', '```a``` `b` ``c``', '```````',
  '![alt](a.png)', '![a](b)![c][d]', '![open', '![a\nb](c)', '[text](https://a.example)', '[a][b]', '[a] (b)', '[a\nb](c)', '[open', '[a](b [c](d)',
  '[^1]: Note', 'a[^1]b\n[^1]: Note', '[^]x]', '[^', '[ref]: https://a.example "T"', ' [ref]: x', 'text\n[ref]: x', 'text\n\n[ref]: x',
  '> quote\n>> two\n\n>three', '\n> a', '    > no', '<b>x</b> <!-- c -->', 'a < b > c', 'a <= b > c', 'é# a\n# b', '#\n\r# a', '#\n\n# a', '#\r\n# a', '#\n\u2028# a', '#\n\r\t# a', '****a*', '*****a* b', '**** a*', '````a```', '`````a```', '`````', '``````a```', 'a*\n*b*', 'one two <= b <i>c</i>', 'one two < b <i>c</i>', 'a< b > c', 'a<= b > c', 'a  b> c', 'a <b > c', '\t<\tb > c', '1 <2> 3', '<b', 'x > y',
  link, `see ${link} now`, `\`${link}\``, `\`a\n\n${link}\``, `\`\`\`\n${link}\n\`\`\``, `~~~\n${link}\n~~~\n${link}`, `\\${link}`, `\\\\${link}`,
  `[a](${link})`, `[a]: ${link}`, `[a]:\n${link}`, `<!-- ${link} --> ${link}`, `<a title="${link}">x</a> ${link}`, `<a title='>' ${link}`,
  `<![CDATA[${link}]]>${link}`, `<?x ${link}?>${link}`, `a < ${link}`, `    ${link}`, `\t${link}\n\n${link}`, `- a\n\n      ${link}\n\n  ${link}`,
  `1. a\n\n       ${link}`, `para\n    ${link}`, `\ue000 ${link} \ue0000\ue001`, '<HTTPS://A.EXAMPLE/_x_>', '<https://>', '<https:///x>', '<https://a b>',
  '<https://a.example/\u017f_x_y>', `---\n${link}\n---\n    ${link}`, `a\r    ${link}\r\r${link}`, `\`x\r\n\r\n${link}\r\n`,
  `<a\n    b="${link}">\n\n${link}`, `\`a\n    b\` ${link}`, `\`\`\`\`\n\`\`\`\n${link}\n\`\`\`\`\n${link}`, `\`\`\` \`\n${link}`,
  '\u00a0# a\ufeff\n\u0085# b', '😀 **日本** _é_é_', 'é_a_', 'a\r\n- b\r\n# c\r\n', '\u2028- a\u2029> b',
  // Code and fences around the last address.
  `a\r\r    ${link}`, `x ~~~\r\r    ${link}`, `~~~\na\n~~~ b\n${link}\n~~~\n${link}`, `\`\`\`\na\n\`\`\`\tb\n${link}\n\`\`\`  \n${link}`,
  `-      a\n\n      ${link}\n\n       ${link}`, `1.     a\n\n       ${link}\n\n   ${link}`,
  // What the long random run found to matter.
  '<https://"<http://b.example/*x*>- ', '\n***\n- a\n\n      : - - -"t"<https://*\\<https://i_j_>\t~~\n~~~\n]: \n```\n\n~~~\n_- __b1__<HTTP://c>', '`<b ![\n\n- a\n\n      ``> : <![CDATA[==\\<https://i_j_><https://a.example/a_b_c>==\n    <https://l>',
  '## : ``` - \n\n `<https://k>`', '`<<b \n~~~\n["`<https://k>` "t"`', '# </b>.\n    <https://l>`: </b>`\n',
  // Tabs and margins in a list.
  `- a\n\n  \t${link}`, `- a\n\n \t${link}`, `1. a\n\n   \t${link}`, `- a\n\n  b\n\n     ${link}`, `- a\n\n  b\n\n      ${link}`, `- a\n  - b\n\n    c\n\n       ${link}`,
  // What comes right after a pair, by its width in UTF-16.
  '_a_é_b_', '_a_、_b_', '_a_\u2028_b_', '_a_😀_b_', '___é_x_', '___😀_x_',
];

const pieces = ['*', '**', '_', '__', '`', '``', '```', '~', '~~', '~~~', '#', '## ', '# ', '- ', '+ ', '1. ', '12.', '> ', '>', '\n', '\n', '\n\n', '\r\n', '\r',
  ' ', ' ', '   ', '    ', '\t', 'a', 'b1', 'word', 'x_y', '=', '==', '---', '***', '- - -', '[', ']', '(', ')', '![', '](', ']: ', '[^', '[^1]', ': ', '"t"', '<', '<=',
  '<b>', '</b>', '<b ', '<!--', '-->', '"', "'", '\\', '\ue000', '\ue001', '\u2028', '\u00a0', '\ufeff', 'é', '😀', '0', '|', '.', '\u0085'];
const links = ['<https://a.example/a_b_c>', '<http://b.example/*x*>', '<https://', '<HTTP://c>', '<https://d', '](<https://e_f_g>)', ']: <https://h>', '\\<https://i_j_>',
  '`<https://k>`', '\n    <https://l>', '\n```\n', '\n~~~\n', '\n~~~\n', '\n\n', '<a href="', '<![CDATA[', ']]>', '<?', '?>', '<!x', '\n- a\n\n      '];
const piece = (random: Random) => random.pick(pieces);
const pieceOrLink = (random: Random) => random.below(4) === 0 ? random.pick(links) : random.pick(pieces);

export default {
  'strip-markdown': { call: stripMarkdown, inputs: written.map((text) => [text]) },
  'strip-markdown-random': { call: stripMarkdown, inputs: randomTexts(31, samples, 24, piece).map((text) => [text]) },
  'strip-markdown-random-links': { call: stripMarkdown, inputs: randomTexts(32, samples, 24, pieceOrLink).map((text) => [text]) },
};
