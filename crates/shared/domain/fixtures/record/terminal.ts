import * as roundTrip from '../../../../../src/shared/pty/round-trip-input';
import { PTY_HOST_LOST_EXIT_CODE, PTY_HOST_LOST_NOTICE_WINDOW_MS } from '../../../../../src/shared/pty/pty-host';
import * as templates from '../../../../../src/shared/templates/task-template-vars';
import * as escapes from '../../../../../src/shared/templates/template-escape';
import { englishText } from '../../../../../src/shared/i18n/english';
import * as ansi from '../../../../../src/shared/terminal/ansi-strip';
import * as limits from '../../../../../src/shared/terminal/terminal-link-limits';
import * as looks from '../../../../../src/shared/terminal/terminal-native-defaults';
import * as paste from '../../../../../src/shared/terminal/terminal-paste';
import { wcwidthV11 } from '../../../../../src/shared/terminal/xterm-unicode11';
import * as shells from '../../../../../src/shared/utils/shell-quote';
import * as slugs from '../../../../../src/shared/utils/slugify';
import type { PastedImageCapability } from '../../../../../src/shared/types';
import { constant, each, pairs } from './helpers';

const curly = '\u201cdouble\u201d \u201elow\u201f \u2018single\u2019 \u201alow\u201b';
const texts = [
  '', ' ', 'plain', 'a b', 'C:\\dir\\', 'C:\\dir\\\\', 'C:\\Program Files\\bin', 'a"b', 'x" & echo X & "', 'a\\"b', "it's", "it's \\ here", 'use `code` and $HOME', '$HOME $(x) (y) {z} # | ;', '%PATH%', '100% done',
  'a%%b', 'C:\\dir\\%X%\\', 'a\\\\%b', 'a\r\nb\nc\rd\te', '\n\r\n\r', '  two  spaces \t\t and\r\n\r\ntabs  ', '\u00A0 kept \u00A0', '\uFEFFx\u0085', 'é🚀 ü', curly, 'opus', 'C:/Users/dev/app/event-bridge.js', 'a.b_c:d', 'a;b',
  'a&b', 'back\\slash', '\\', '\\\\', '"', '%', '\\%', '!bang!', '<a>[b]{c}', '\u0000\u0007\u001b\u007f\u2028', "o'brien",
];
const shellNames = [
  '', 'cmd', 'cmd.exe', 'CMD.EXE', 'C:\\Windows\\System32\\cmd.exe', 'C:/Windows/cmd.exe', 'cmder', 'pwsh', 'pwsh.exe', 'powershell', 'powershell.exe', 'C:\\Program Files\\PowerShell\\7\\pwsh.exe', 'wsl', 'wsl.exe',
  'WSL -d Ubuntu', 'wsl -d my-pwsh', 'wsl -d cmd', 'bash', 'git-bash', 'zsh', '/bin/bash', 'nu', 'NU.exe', 'C:\\Program Files\\nu\\bin\\nu.exe', ' nu ', ' cmd ', '/opt/menu/bin/bash', 'menu', '/usr/bin/nushell-helper',
  'fish', '/usr/bin/fish', '/opt/fisheye/bin/bash', 'fish.exe.exe', '/opt/powershell/bin/nu', '/opt/cmd/fish', 'nu/', '.exe',
];
const paths = [
  'C:\\Users\\dev\\file.txt', 'D:\\a b\\c.txt', 'c:', 'C:relative\\x', '/already/posix path.txt', '\\\\server\\share\\x', '1:\\x', 'CC:\\x', 'é:\\x', 'C:\\one\\two\nthree\\four', 'C:\\one\u2028\\two', '', "/tmp/it's.txt",
  'C:\\a`b\\note $x.txt', `C:\\a\\${curly}.txt`, '/home/dev/a"; ls; "b.txt', 'C:\\a\\100%\\x.txt', '/home/dev/My  Docs/a.txt', 'C:\\Program Files\\', 'file.txt', 'tab\there',
];
const images = ['a.png', 'A.PNG', 'C:\\x\\shot.JPeG', '/tmp/.png', '/tmp/no', 'a.b/c', 'a.tar.gz', 'x.', 'dir.png/x', 'dir\\x.webp', '..png', ''];
const capabilities: (PastedImageCapability | undefined)[] = [
  undefined, {}, { pastedImageNativeExtensions: ['png', 'jpg', 'jpeg', 'webp'] }, { pastedImageNativeExtensions: ['jpg'] }, { pastedImageNativeExtensions: [] }, { pastedImageNativeExtensions: [''] },
  { pastedImageReferenceTemplate: 'Read this image: {path} ' }, { pastedImageNativeExtensions: ['png'], pastedImageReferenceTemplate: 'See {path} and {path}' }, { pastedImageReferenceTemplate: '@' }, { pastedImageReferenceTemplate: '' },
];

const link = '\x1b]8;id=u-1hh8tfm%2275790205556602265;http://localhost:${(server.address()\x1b\\http://localhost:${(server.address()\x1b[m\x1b]8;;\x1b\\';
const outputs = [
  '', 'plain', '\x1b[31mred text\x1b[0m plain\x07', 'line one   \r\nline two\x1b[31m colored\x1b[0m   \r\n', 'first' + ' '.repeat(50) + 'after\nsecond   \t \n', 'above\n \t  \t\nbelow', 'a\r\r\r\rb\n\n\n\n\nc',
  'x  \u2028y\t\u2029z ', 'x \u00A0\nz', link, `a ${link} b`, '\x1b]0;title\x07after', '\x1b]0;title never ended', '\x1bPdcs\x1b\\x\x1bXsos\x1b\\y\x1b^pm\x1b\\z\x1b_apc\x07!', '\x90dcs\x9cx\x9dosc\x07y\x9epm\x9cz\x9fapc\x9c!\x98sos\x9c',
  '\x9b31mred\x9b0m', '\x1b[?25l\x1b[2J\x1b[1;1H\x1b[38;2;1;2;3mx', '\x1b(B\x1b=\x1b>\x1bM\x1b7y', '\x1b', 'x\x1b', '\x1b[', '\x1b[31', '\x1b[1;', '\x1b[?25 ', '\x1b]', '\x1b]8', '\x1b]8;', '\x1b]8;;http', 'text\x1b]8;;http\x1b', '\x1b]0;t', '\x1bP1',
  '\x1b(', '\x1b #', 'a\x1b[31mb\x1b[3', '\x1b\x1b[', '\x1b\x1b', '\x1b]a\x1b[', '\x00\x01\x08\x0b\x0c\x0e\x1f\x7f\t\n\r', '\x80\x85\x9f', '\x1b]8;;https://example.com/a\x07label\x1b]8;;\x07', '\x1b]8;;\x1b\\', 'Worked\x1b[1Cfor\x1b[C11s',
  'a\x1b[3Cb', 'a\x1b[0Cb\x1b[007Cc', 'a\x1b[9999Cb', 'a\x1b[99999999999999999999999Cb', '\x1b[HThe command line is too long.\x1b[3;1HC:\\project>\x1b[?25h', 'No conversation \x1b[3;17H\x1b[Kfound', 'a\x1b[;1Hb\x1b[1Hc\x1b[2;1;1Hd', '日本\x1b[1m🚀\x1b[0m é',
  '\x1b[31\u0000m', '\x1b]multi\nline\x07x', '\x1b\x1b]x\x07y', '$1 ${1} \x1b]8;;$1\x07x', '\x1b[1;2', '\x1bé', '\x1b]é🚀', 'a\x1bXab', 'a\x1b^ab', 'a\x1b_ab',
];
const oversize = [`\x1b]${'a'.repeat(4094)}`, `\x1b]${'a'.repeat(4095)}`, `\x1b]8;id=1;${'a'.repeat(5000)}`, `\x1b[${'1;'.repeat(3000)}`, `\x1b]8;id=1;${'a'.repeat(5000)}\x1b`, `\x1b]${'🚀'.repeat(2047)}`, `\x1b]${'🚀'.repeat(2047)}a`];

const stripAll = (chunks: string[]) => {
  const strip = ansi.createHyperlinkStripper();
  return chunks.map((chunk) => strip(chunk));
};
const cuts = Array.from({ length: link.length - 1 }, (_unused, index) => [`a ${link.slice(0, index + 1)}`, `${link.slice(index + 1)} b`]);

/** Every code point where the width changes, with the width from there on. */
const widthRuns = () => {
  const runs: [number, number][] = [];
  for (let codePoint = 0; codePoint <= 0x10ffff; codePoint += 1) {
    const width = wcwidthV11(codePoint);
    if (runs.at(-1)?.[1] !== width) runs.push([codePoint, width]);
  }
  return runs;
};

export default {
  'shell-kinds': {
    call: (name: string) => [shells.isCmdShell(name), shells.isPowerShellShell(name), shells.isUnixLikeShell(name), shells.shellProgramName(name), shells.isNushellShell(name), shells.isFishShell(name)],
    inputs: each(shellNames),
  },
  'shell-quotes': {
    call: (text: string) => ({
      nushell: shells.quoteForNushell(text),
      fish: shells.quoteForFish(text),
      bare: shells.isBareShellToken(text),
      pty: shells.sanitizeForPty(text),
      powershellSingle: shells.escapeForPowerShellSingleQuoted(text),
      powershellDouble: shells.escapeForDoubleQuotedShell(text, false),
      cmd: shells.escapeForDoubleQuotedShell(text, true),
      percent: shells.escapePercentForCmd(text),
      executable: shells.quoteCmdExecutable(text),
    }),
    inputs: each(texts),
  },
  'slugify': {
    call: (text: string, length?: number) => (length === undefined ? slugs.slugify(text) : slugs.slugify(text, length)),
    inputs: [
      ...['', 'Fix the login page', '  --Hello, World!--  ', 'ÉCLAIR café', '日本語', 'a'.repeat(30), 'abcdefghijklmnopqrs-tuv', 'abcdefghijklmnopqr--tuv', 'K İstanbul', '#1302: Fix_it 🚀 now', '---'].map((text): [string] => [text]),
      ['Fix the login page', 0], ['Fix the login page', 4], ['Fix the login page', 100],
    ],
  },
  'auto-branch-names': {
    call: (name: string) => [slugs.computeAutoBranchName(name, 'a1b2c3d4'), slugs.hasAutoBranchShape(name)],
    inputs: each(['', 'fix-a1b2c3d4', 'fix-12345678', 'fix-1234567a', 'fix-A1B2C3D4', '-a1b2c3d4', 'a1b2c3d4', 'fix-a1b2c3d', 'fix-a1b2c3d45', 'fix-a1b2c3d4\n', 'fix-a1b2c3dg', 'é-abcdef12', 'fixéabcdef12', 'éééé', 'x-feature-deadbeef']),
  },

  'template-variables': constant([
    templates.DEFAULT_SPAWN_PROMPT_TEMPLATE,
    templates.TASK_TEMPLATE_VAR_NAMES,
    templates.TASK_TEMPLATE_VARS.map((info) => ({ ...info, description: englishText(info.description), availability: info.availability ? englishText(info.availability) : null })),
  ]),
  'template-vars-for': { call: (context: templates.TaskTemplateContextName) => templates.templateVarsFor(context).map((info) => info.name), inputs: each(['automation', 'spawn', 'workflow'] as const) },
  'template-scan': {
    call: (template: string) => [[...template.matchAll(templates.TEMPLATE_VARIABLE_PATTERN)].map((match) => match[1]), templates.templateUsesVar(template, 'title')],
    inputs: each(['', '{{title}} {{nope}}', '{{ title }}', '{{{title}}}', '{{título}}', '{{a}}{{b_1}}', '{title}', '{{title', '{{}}']),
  },
  'template-escapes': {
    call: (value: string) => (['none', 'shell', 'json', 'url'] as const).map((escape) => escapes.applyTemplateEscape(value, escape)),
    inputs: each([...texts, "-_.!~*'()/?&=+,", '\b\f\u001f']),
  },

  'strip-ansi': {
    call: (text: string) => ({
      codes: ansi.stripAnsiControlCodes(text),
      escapes: ansi.stripAnsiEscapes(text),
      transcript: ansi.sanitizeTranscriptText(text),
      readable: ansi.readableTerminalText(text),
      links: ansi.exposeHyperlinkTargets(text),
      partial: text.match(ansi.TRAILING_PARTIAL_ESCAPE)?.[0] ?? '',
    }),
    inputs: each(outputs),
  },
  'carry-for-partial-escape': { call: ansi.carryForPartialEscape, inputs: each(['', '\x1b[3', ...oversize]) },
  // The rest of the text, because the place itself counts UTF-16 units.
  'skip-truncated-string-sequence': {
    call: (data: string) => data.slice(ansi.skipTruncatedStringSequence(data)),
    inputs: each([
      '', 'example.com/a\x1b\\label', 'a title\x07text', '\x1b\\text', 'hello world', 'hello\x1b[31mred', 'hello \x1b]8;;https://example.com\x1b\\', 'hello\r\nworld\x07', `${'a'.repeat(5000)}\x1b\\`, 'x\x1b', '\x1b', 'é🚀\x07é',
      `${'a'.repeat(4095)}\x07x`, `${'a'.repeat(4096)}\x07x`, `${'a'.repeat(4095)}\x1b\\x`, `${'🚀'.repeat(2047)}a\x07x`, `${'🚀'.repeat(2048)}\x07x`, '\x7f\x85\x07x',
    ]),
  },
  'hyperlink-stripper': {
    call: stripAll,
    inputs: each([
      ...cuts, ['plain \x1b[31mred\x1b[0m'], ['a \x1b]8;;https://example.com\x07b\x1b]8;;\x07 c'], ['\x1b[31mred\x1b[0m\x1b]0;title\x07'], ['text\x1b', '[31mred'], ['x\x1b', '', ']', '8', ';;u', '\x1b', '\\label'],
      [`\x1b]8;;${'a'.repeat(4091)}`, '\x07b'], [`\x1b]8;;${'a'.repeat(4092)}`, '\x07b'], ['\x1b]8', '0;x\x07y'], ['x\x1b]', '0;t\x07'], ['\x1b]8;;a\x1b', 'b\x07c'], [`\x1b]8;;${'é'.repeat(3000)}`, '\x07b'],
    ]),
  },

  'terminal-constants': constant([limits.MAX_LINK_PATHS_PER_ROW, limits.MAX_PRINTED_PATH_LENGTH, PTY_HOST_LOST_EXIT_CODE, PTY_HOST_LOST_NOTICE_WINDOW_MS]),
  'native-terminal-defaults': { call: looks.nativeTerminalDefaults, inputs: each(['win32', 'darwin', 'linux', 'freebsd', '']) },
  'is-previous-terminal-default': {
    call: (fontFamily?: string | null, fontSize?: number | null) => looks.isPreviousTerminalDefault({ fontFamily, fontSize }),
    inputs: pairs([looks.PREVIOUS_TERMINAL_DEFAULTS.fontFamily, 'Menlo', null, undefined], [14, 13, null, undefined]),
  },
  'convert-path-for-shell': {
    call: paste.convertPathForShell,
    inputs: pairs(paths, ['wsl', 'WSL.exe', 'bash', 'fish', 'nu', 'cmd.exe', 'pwsh']).flatMap(([path, shell]): [string, string, string][] => [[path, shell, 'win32'], ...(shell === 'wsl' ? [[path, shell, 'linux'] as [string, string, string]] : [])]),
  },
  'quote-for-shell': { call: paste.quoteForShell, inputs: pairs(paths, ['wsl', 'fish', '/usr/bin/nu', 'cmd.exe', 'pwsh.exe', '', undefined]) },
  'image-paste': {
    call: (filePath: string, capability?: PastedImageCapability) => [paste.resolveImagePasteText(`"${filePath}"`, filePath, capability), paste.needsImageNormalization(filePath, capability)],
    inputs: pairs(images, capabilities),
  },
  'format-image-reference': { call: paste.formatImageReference, inputs: pairs(['a.png', '$&'], [undefined, '', 'See {path}', 'See']) },
  'drop-paste-packets': { call: paste.dropPastePackets, inputs: each([[], ['a'], ['a', 'b c', '']]) },
  'terminal-widths': { call: widthRuns, inputs: [[]] },

  'round-trip-input': {
    call: (data: string) => [roundTrip.isSingleMouseReport(data), roundTrip.isSingleKeystroke(data)],
    inputs: each([
      '', 'x', ' ', '~', '\x7f', '\x08', '\x1f', '\r', '\n', 'xy', 'é', '🚀', '\x1b[<64;10;5M', '\x1b[<0;3;4m', '\x1b[<64;10;5M\x1b[<64;10;5M', '\x1b[<64;10;5M\n', '\x1b[<٤;1;1M', '\x1b[<;1;1M', '\x1b[M`!!', '\x1b[M`!', '\x1b[M`!!!', '\x1b[M\n\n\n',
      '\x1b[M🚀', '\x1b[M🚀!', '\x1b[Méé!', '\x1b[O\x1b[I', '\x1b[I', 'hello', '\x80',
    ]),
  },
};
