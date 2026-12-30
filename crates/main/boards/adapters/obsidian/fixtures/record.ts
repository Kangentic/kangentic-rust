// Records what the app reads from an Obsidian vault: src/main/boards/adapters/obsidian/*. The vault is in memory.
import { ObsidianChecklistAdapter, ObsidianNotesAdapter } from '../../../../../../src/main/boards/adapters/obsidian/adapter';
import { taskPriorityName, taskTitle } from '../../../../../../src/main/boards/adapters/obsidian/checklist-mapper';
import { buildVaultIndex, embedTargets, resolveEmbed } from '../../../../../../src/main/boards/adapters/obsidian/embeds';
import { isKanbanBoard, propertyList, propertyText, splitNote } from '../../../../../../src/main/boards/adapters/obsidian/frontmatter';
import { bodyTags, codeLineMask, inlineTags, noteName, stripInlineTags, uniqueTags } from '../../../../../../src/main/boards/adapters/obsidian/markdown-text';
import { buildObsidianLabel, parseObsidianFolder } from '../../../../../../src/main/boards/adapters/obsidian/url-parser';
import { readVaultItems, type VaultItemKind } from '../../../../../../src/main/boards/adapters/obsidian/vault-reader';
import { inOrder, outcomeOf } from '../../../shared/fixtures/fake-fetch';

type Step = [method: string, ...given: unknown[]];
const text = (...lines: string[]): string => lines.join('\n');
const each = <T>(values: T[]): Array<[T]> => values.map((value) => [value]);

const vault: Record<string, string> = {
  'C:/Vaults/Work/.obsidian/templates.json': '{"folder":"/Meta\\\\Templates/"}',
  'C:/Vaults/Work/.obsidian/plugins/x/data.json': '{}',
  'C:/Vaults/Work/.trash/Old.md': 'old',
  'C:/Vaults/Work/Meta/Templates/Project.md': '- [ ] template',
  'C:/Vaults/Work/Meta/Templates.md': 'beside the templates',
  'C:/Vaults/Work/Assets/hero image#1.png': 'png',
  'C:/Vaults/Work/Assets/brief.pdf': 'pdf-bytes',
  'C:/Vaults/Work/caf\u00e9 [draft]~100%.png': 'accent',
  'C:/Vaults/Work/README.MD': '# Readme\n\nTop level #Start and #start again, #1 and #a/b/ too.',
  'C:/Vaults/Work/Notes/\u00c4rger.md': 'umlaut', 'C:/Vaults/Work/Notes/b.md': '', 'C:/Vaults/Work/Notes/A.md': '\uFEFF  \n\n  text after blank lines  \n\n', 'C:/Vaults/Work/Notes/c.txt': 'no note',
  'C:/Vaults/Work/Projects/Website relaunch.md': text(
    '---', 'status: Completed', 'Priority: high', 'tags: [web, "q4", Web]', 'tag: extra', 'due: 2026-12-05', 'owner: Dana', 'reviewers:', '  - Sam', '  - Alex', 'empty:', 'aliases: [Relaunch]', '---',
    '', 'Move the site. #seo ![[hero image#1.png]] ![[hero image|300]] ![](<../Assets/hero image%231.png>)', '![[brief.pdf]] ![[gone.png]] ![[Notes/b]] ![again](../Assets/brief.pdf "title")', '![x](https://example.com/a.png) ![[cafe\u0301 [draft]~100%.png]]', '![](/caf%C3%A9%20[draft]~100%25.png)',
    '```', '#notatag', '```', 'Issue #123 and `#code` are not tags.', '',
  ),
  'C:/Vaults/Work/Projects/List.md': text(
    '- [ ] before any heading', '## Launch checklist ##', '- [ ] Redirect the old blog URLs #seo', '- [/] Compress the hero images \u23eb \u{1F4C5} 2026-11-28 #perf ^img42', '* [x] Pick the body font \u2705 2026-11-10', '1. [-] Drop the carousel', '2) [X] Done too ![[brief.pdf]] ![[gone.png]]',
    '- [ ] Same words', '  - [?] same WORDS #tag', '- [ ] #only-a-tag', '- [] no mark', '- [ ]no space', '- [\u{1F600}] an emoji', '```', '- [ ] in code', '```', '***', '# ', '- [ ] after an empty heading', '- [x] with a carriage return\r', '- [ ] line\u2028separator', '#hash without a space', '- [ ] last',
  ),
  'C:/Vaults/Work/Projects/Board.md': text(
    '---', 'kanban-plugin: board', '---', '- [ ] before a lane', '## Backlog', '', '- [ ] Draft the pricing FAQ', '## Doing', '### Sub heading', '- [/] Compress the hero images \u{1F53A}', '## Done', '', '**Complete**', '- [ ] Pick the body font', '## Later', '- [x] not **Complete**', '**Complete**', '- [ ] still open', '##  ', '- [ ] in a lane with no name', '***', '## Archive', '- [x] Archived card',
  ),
  'C:/Vaults/Work/Projects Archive/Old.md': 'only shares the start of a name',
  'C:/Outside/note.md': 'in no vault', 'C:/Outside/.secret': 'x', 'C:/Broken/.obsidian/templates.json': 'not json', 'C:/Broken/a.md': 'a', 'C:/Nested/.obsidian/app.json': '{}', 'C:/Nested/Inner/.obsidian/templates.json': '{"folder":5}', 'C:/Nested/Inner/a.md': 'inner', 'C:/Nested/b.md': '- [ ] outer',
};

const folders = Object.fromEntries(Object.keys(vault).map((file) => [file, '']));

const adapterCall = (kind: VaultItemKind, steps: Step[]): Promise<unknown[]> => {
  const adapter = kind === 'notes' ? new ObsidianNotesAdapter() : new ObsidianChecklistAdapter();
  const run = ([method, ...given]: Step): unknown => {
    const repository = given[0] as string;
    switch (method) {
      case 'fetch': return adapter.fetch({ source: adapter.id, repository, page: given[1] as number, perPage: 100 }, (source, ids) => new Set(source === adapter.id ? ids.slice(0, given[2] as number) : [])).then(inOrder);
      case 'check': return adapter.checkCli(repository);
      case 'ids': return adapter.listExternalIds({ source: adapter.id, repository });
      case 'files': return adapter.downloadFileAttachments((given[0] as string[]).map((url) => ({ url, filename: url.split('/').pop() ?? '', sizeBytes: 0 })));
      default: throw new Error(method);
    }
  };
  return steps.reduce<Promise<unknown[]>>(async (done, step) => [...await done, await outcomeOf(() => run(step))], Promise.resolve([]));
};

const work = 'file:///C:/Vaults/Work';
const files = ['Assets/gone.png', 'Assets', '', '.obsidian/plugins/x/data.json', '.trash/Old.md', 'Assets/brief.pdf', 'Assets/hero%20image%231.png', 'Assets/../Assets/brief.pdf', 'Assets%2Fbrief.pdf', 'Assets%5Cbrief.pdf', 'Assets/%FF.pdf', '../../Outside/note.md'].map((file) => `${work}/${file}`);

const index = ['Assets/deep/logo.png', 'logo.png', 'Projects/logo.png', 'Projects/Plan.md', 'Assets/old.jpg', 'Projects/img/a.png', 'shared.png', 'Plan v1.2.md', 'Assets/photo.2024.png', 'Assets/Hero.png', 'caf\u00e9.png', 'x/b.png', 'y/b.png', 'longer/c.png', 'z/c.png', 'Case.png', 'case.png', 'Other/.hidden.png'];

export default {
  'obsidian-items': {
    call: async (folder: string, kind: VaultItemKind) => outcomeOf(() => readVaultItems(folder, kind)),
    files: vault,
    inputs: ['C:/Vaults/Work', 'C:/Vaults/Work/Projects', 'C:\\Vaults\\Work\\Notes\\', 'C:/Vaults/Work/Projects/../Meta/.', 'C:/Vaults/Work/Gone', 'C:/Outside', 'C:/Broken', 'C:/Nested', 'C:/Nested/Inner', 'C:/Nested/b.md'].flatMap((folder): Array<[string, VaultItemKind]> => [[folder, 'notes'], [folder, 'checklist']]),
  },
  // Properties that are never closed. The note is in the list all the same.
  'obsidian-broken-note': {
    call: async (folder: string, kind: VaultItemKind) => outcomeOf(() => readVaultItems(folder, kind)),
    files: { 'C:/Vaults/Work/.obsidian/app.json': '{}', 'C:/Vaults/Work/Open.md': text('---', 'title: x', 'no closing fence'), 'C:/Vaults/Work/Whole.md': 'whole', 'C:/Vaults/Work/Bare.md': text('---', 'mood: calm', '---') },
    inputs: [['C:/Vaults/Work', 'notes']] as Array<[string, VaultItemKind]>,
  },
  'obsidian-adapter': {
    call: adapterCall,
    files: vault,
    now: '2026-11-17T12:00:00.000Z',
    inputs: [
      ['notes', [['fetch', 'C:/Vaults/Work', 1, 2], ['fetch', 'C:/Vaults/Work', 2, 0], ['ids', 'C:/Vaults/Work/Projects'], ['fetch', 'C:/Gone', 1, 0], ['fetch', 'C:/Outside', 0, 0]]],
      ['checklist', [['fetch', 'C:/Vaults/Work/Projects', 1, 3], ['ids', 'C:/Nested']]],
      ['notes', [['check', undefined], ['check', ''], ['check', 'C:/Vaults/Work/Notes'], ['check', 'C:/Gone'], ['check', 'C:/Outside']]],
      ['checklist', [['files', files], ['files', [`file://server/share/a.png`, 'https://example.com/a.png', 'not an address', 'file:///Vaults/Work/Assets/brief.pdf', 'file://localhost/C:/Vaults/Work/Assets/brief.pdf', 'C:/Vaults/Work/Assets/brief.pdf', `${work}/Assets/brief.pdf?a#b`]]]],
    ] as Array<[VaultItemKind, Step[]]>,
  },
  'obsidian-folder': {
    call: (folder: string) => outcomeOf(() => [parseObsidianFolder(folder).repository, buildObsidianLabel(folder)]),
    files: folders,
    inputs: each(['C:/Vaults/Work', 'C:/Vaults/Work/', 'C:\\Vaults\\Work\\Projects', 'C:/Vaults/Work/Projects/..', 'C:/Vaults/Work/README.MD', 'C:/Vaults/Work/Gone', 'C:/Outside', 'C:/Nested/Inner']),
  },
  'obsidian-shared-folder': {
    call: (folder: string) => outcomeOf(() => [parseObsidianFolder(folder).repository, buildObsidianLabel(folder)]),
    files: { '//server/share/Team/.obsidian/app.json': '', '//server/share/Team/Notes/a.md': '' },
    inputs: each(['//server/share/Team', '\\\\server\\share\\Team\\Notes\\', '//server/share/Team/Notes/..', '//server/share/Gone', '//server/share']),
  },
  'obsidian-label': {
    call: buildObsidianLabel,
    files: folders,
    inputs: each(['C:/Vaults/Work', 'C:/Vaults/Work/', 'C:/Vaults/Work/Notes', 'C:/Vaults/Work/Gone', 'C:/Outside', 'C:/', 'C:/Nested/Inner']),
  },
  'obsidian-properties': {
    call: (note: string) => {
      const { properties, body } = splitNote(note);
      return { properties, body, isBoard: isKanbanBoard(properties), title: propertyText(properties, 'title') ?? null, tags: propertyList(properties, 'tags') };
    },
    inputs: each([
      ...[
        ['title: "Launch: phase 2"', 'status: active # set by hand', 'tags: [web, "q4"]', 'aliases:', '  - Relaunch', '  - Site v2', "owner: 'Dana''s'"], ['summary: |', '  line one', '    line two', '', '  line three', 'tags: a, b,, c ', 'project: "[[Website]]"'],
        ['folded: >-', '  one', '', '  two   three', 'literal: |+', '\ta', '\tb', '', 'after: x'], ['tags:', '- a', '-', '- "b # c" # d', '-  e # f', 'title: [first, second]'], ['title:', '  nested: value', '  other: 1', 'tags: ', '', ''], ['tags:', '  - a', '  b'],
        ['# a comment', '  indented: no', 'key:value', 'a:b: c', '"quoted key": 1', "'single': 2", '-dash: 3', '#hash: 4', ': empty', 'key : 5', 'TITLE: Loud', 'title: second'], ['tags: [a, "b, c", \'d, e\', , "open, f]', 'title: []', 'x: [[Link]]', 'y: [', 'z: ["a"'],
        ['title: "a \\"b\\" \\\\ \\n \\t \\x"', 'x: "', "y: '", "tags: ''"], ['title:   ', 'tags: #none', 'x: a#b', 'y: a\u00a0# b', 'z:\tq'], ['kanban-plugin:', 'title: \u{1F600} emoji', '\u{1F600}key: 1'], ['x: |', ' \u00a0', '  a', 'y: >', 'z: |x'], ['x: a\rb', 'y: c\u2028d'], ['---', 'title: x'], [],
      ].map((lines) => text('---', ...lines, '---', 'Body.')),
      '---\ntitle: x\nno closing fence', '\uFEFF---\r\ntitle: Ship it\r\nstatus: done\r\n---\r\nBody\r\n', '\uFEFFplain', '', '---', '---\n---', '---\n---\n', '--- \t\n\n---\t\nx', '----\na: b\n---\n', ' ---\na: b\n---\n', '---\ntitle: x\n--- not the end\ntags: a\n---', '---\ntitle: x\n---more', '---\r\na: 1\r\r\n---\r\n', 'text\n---\na: b\n---\n',
    ]),
  },
  'obsidian-task': {
    call: (task: string) => [taskTitle(task), taskPriorityName(task)],
    inputs: each([
      'Compress the hero images \u23eb \u{1F4C5} 2026-11-28 #perf ^img42', 'Water plants \u{1F501} every week \u{1F4C5} 2026-11-20 \u2705 2026-11-19', 'a \u{1F53A}', 'a \u{1F53C}\uFE0F b', 'a \u{1F53D}', 'a \u23ec', 'a', '', '\u{1F4C5}2026-11-28', '\u{1F4C5}\uFE0F  2026-11-28x', '\u{1F4C5} 26-11-28', '\u23f3 2026-01-01 \u{1F6EB} 2026-01-02 \u2795 2026-01-03 \u274c 2026-01-04 end',
      '\u{1F501}\uFE0F every month when done #tag rest', '\u{1F501} until ^block', '\u{1F194} abc_1 \u26d4 d-1,e2 \u{1F3C1} delete more', '\u{1F3C1}', 'x ^not a block', 'x ^block-1  ', '^start', 'Fix login #123', 'Rename `#private` field #backend', '`a` #b`c #d` #e/ #f/g/ #/', 'a#b #\u00fcber #\u65e5\u672c #a.b', '  spaced \u00a0 out  ', 'a \u23ec \u{1F53A}',
    ]),
  },
  'obsidian-tags': {
    call: (note: string) => ({ body: bodyTags(note), line: inlineTags(note), stripped: stripInlineTags(note), mask: codeLineMask(note.split(/\r?\n/)), unique: uniqueTags(note.split(' ')), name: noteName(note) }),
    inputs: each(['#a #A ##b ### #a', '~~~\n```\n#x\n~~~\n#y', '````\n```\n#x\n````\n#y', '```\n#open', '  ```js\n#x\n  ```  \n#y', '```\n````\n#z', '``\n#a\n``', 'a `b\n#c` d', '#1 #1a #- #_ #1/ #//', 'x/y.MD', 'a.md.md', '.md', 'md', 'a/\u00e9', '\ta\t#b\r\n#c\r']),
  },
  'obsidian-embeds': {
    call: (target: string, note: string) => ({ targets: embedTargets(target), resolved: resolveEmbed(target, note, buildVaultIndex(index)) }),
    inputs: [
      ...['logo.png', 'Assets/old.jpg', './img/a.png', '../shared.png', '../../shared.png', 'img/a.png', '/Assets/old.jpg', '//Assets//old.jpg', '/../outside.png', 'Assets\\old.jpg', 'Assets/./deep/../old.jpg', 'Assets/old.jpg/', 'Plan', 'Plan.md', 'Plan.MD', 'missing.png', 'Plan v1.2', 'photo.2024.png', 'assets/hero.PNG', 'cafe\u0301.png', 'CAF\u00c9.png', 'b.png', 'c.png', 'CASE.png', 'case.png', '.hidden', '.hidden.png', '..', '...', 'a.', 'a.b/', './', '/', 'x/../../logo.png'].flatMap((target): Array<[string, string]> => [[target, 'Projects/Plan.md'], [target, 'Top.md']]),
      ...['![[a.png]] ![[b.png|300]] ![[c.md#part]] ![[ ]] ![[#x]] ![[d\n]]', '![](a.png) ![x]( b.png "t" ) ![x](<c d.png>) ![x](e f.png) ![](<>)', '![](a%20b.png) ![](a%2Fb%23c.png#d) ![](%E0%A4%A.png) ![](%FF) ![](%2523)', '![](https://x.y/a.png) ![](FILE:a.png) ![](data:x) ![](a-b.c+d:e) ![](1a:b.png) ![](\u00e9:b.png)', '![[a]b]] ![[[a]] ![a[b](c.png) ![a]b](c.png) ![](c.png "a"b")', '![](a.png)![[b.png]]', '![](\u00a0a.png\u00a0)'].map((target): [string, string] => [target, 'Top.md']),
    ],
  },
};
