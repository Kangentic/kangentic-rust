// What the plain functions of the originals answer. What draws, or reads a text, is in `record/markup.ts`, which
// comes first because it makes the page the originals find.
import { screens } from './record/markup';
import { columnWidths } from './record/column-widths';
import { keyedInputs, keyedRows } from './record/keyed-rows';
import { rowDrag } from './record/row-drag';
import { draftAddIssueLink, draftRemoveIssueLink, hasIssueLinkChanges, previewIssueLinks } from '../../../../../src/renderer/components/issue-links/issue-link-draft';
import { labelFromSourceText } from '../../../../../src/renderer/components/backlog/import-source-label';
import { groupBoardsByWorkspace } from '../../../../../src/renderer/components/trello/group-boards';
import type { TaskIssueLink, TaskIssueLinkChanges, TrelloBoardSummary } from '../../../../../src/shared/types';
import { externalIssueLinks } from './record/external-issue-link';
import { afterSignInSaved } from './record/after-sign-in-saved';

const link = (number: number, title: string | null = null): TaskIssueLink => ({
  url: `https://github.com/acme/web/issues/${number}`, tracker: 'github', issue_id: String(number), display_id: `#${number}`, repository: 'acme/web', title,
});
const workItem = (project: string): TaskIssueLink => ({
  url: `https://dev.azure.com/acme/${project}/_workitems/edit/42`, tracker: 'azuredevops', issue_id: '42', display_id: '#42', repository: `acme/${project}`, title: null,
});
const byName = workItem('web');
const byGuid = workItem('11111111-2222-3333-4444-555555555555');
const url = (number: number) => link(number).url;

/** A draft goes to the main process as a message, where the order of its two lists says nothing. */
const inOrder = (draft: TaskIssueLinkChanges) => ({ ...('add' in draft && { add: draft.add }), ...('remove' in draft && { remove: draft.remove }) });

const board = (id: string, workspaceName: string | null): TrelloBoardSummary => ({ id, shortLink: `link-${id}`, name: `Board ${id}`, url: `https://trello.com/b/link-${id}`, workspaceName });

const texts = [
  'https://github.com/acme/web.git', 'https://github.com/acme/WEB.GIT', 'acme/web', 'https://gitlab.com/acme/web/-/issues', 'https://acme.atlassian.net/jira/software/projects/WEB/boards/12',
  'https://dev.azure.com/acme/web/_workitems', 'https://dev.azure.com/acme/web/_boards/board/t/Team/Stories', 'openspec/changes/', 'C:\\Users\\dev\\vault\\Notes', 'C:\\Notes', 'C:Notes',
  'https://github.com/acme/web?tab=issues#top', 'gitlab.com/acme/web/-/issues', '/vaults/Work/Projects', 'D:\\vault\\issues', 'vault/Tasks', 'notes/2024', '.changeset', '.changeset/new',
  'https://github.com', 'github.com', '   ', '', 'C:\\', '  https://linear.app/acme/team/ENG/all  ', 'https://trello.com/b/AbC123xy/sprint-board', 'https://app.asana.com/0/1234567890/list',
  'HTTPS://GitHub.com/acme/Issues', 'git+ssh://host/acme/web.git', '://acme/web', '1x://acme/web', 'my notes.md/issues', 'a.b/issues', 'a.bc/issues', 'a.b.c1/issues', 'web.git', '.git', 'acme/.git',
  'https://example.com/\u00c4cme/BOARDS', 'https://example.com/a b/12', '?only=query', 'https://example.com//web//', 'example.com\\acme\\web', 'localhost:8080/acme/view', 'https://localhost:8080/acme/view',
  '\u00a0acme/web\u3000', 'node scripts/list-changes.js', 'https://bitbucket.org/acme/web/browse', 'https://example.com/\u0661\u0662/34', 'https://example.com/\u212aanban/lists',
];

export default {
  ...screens,
  ...columnWidths,
  'preview-issue-links': {
    call: previewIssueLinks,
    inputs: [
      [[link(1), link(2)], { remove: [url(1)], add: [link(3)] }], [[link(1)], { add: [link(1), link(2), link(2)] }], [[link(1)], {}], [[], {}],
      [[link(1), link(1)], {}], [[byName], { add: [byGuid] }], [[byName, byGuid], { remove: [byName.url] }], [[link(1, 'Saved')], { remove: [url(1)], add: [link(1, 'Added')] }],
    ],
  },
  'draft-add-issue-link': {
    call: (...input: Parameters<typeof draftAddIssueLink>) => inOrder(draftAddIssueLink(...input)),
    inputs: [
      [{}, link(2), [link(1)]], [{ add: [link(2)] }, link(2), []], [{}, link(1), [link(1)]], [{ remove: [url(1), url(5)] }, link(1), [link(1), link(5)]],
      [{ remove: [url(1)], add: [link(4)] }, link(1), [link(1)]], [{ remove: [url(9)] }, link(2), []], [{ add: [] }, link(2), []],
      [{ add: [byName] }, byGuid, []], [{}, byGuid, [byName]], [{ remove: [byName.url] }, byGuid, [byName]],
      [{ remove: [byName.url, byGuid.url] }, byGuid, [byName, byGuid]], [{ remove: [byGuid.url] }, byGuid, [byName, byGuid]],
    ],
  },
  'draft-remove-issue-link': {
    call: (...input: Parameters<typeof draftRemoveIssueLink>) => inOrder(draftRemoveIssueLink(...input)),
    inputs: [
      [{}, url(1), [link(1)]], [{ remove: [url(1)] }, url(1), [link(1)]], [{ add: [link(2)] }, url(2), [link(1)]], [{ add: [], remove: [] }, url(7), []],
      [{ add: [link(2), link(3)], remove: [url(9)] }, url(2), [link(1)]], [{ add: [link(1)], remove: [url(1)] }, url(1), [link(1)]],
    ],
  },
  'has-issue-link-changes': {
    call: hasIssueLinkChanges,
    inputs: [[{}], [{ add: [], remove: [] }], [{ add: [link(1)] }], [{ remove: [url(1)] }], [{ add: [], remove: [url(1)] }]],
  },
  'group-boards-by-workspace': {
    call: groupBoardsByWorkspace,
    inputs: [[[board('A', 'Acme'), board('B', null), board('C', 'Acme'), board('D', 'Marketing'), board('E', null), board('F', 'acme'), board('G', '')]], [[]]],
  },
  'label-from-source-text': { call: labelFromSourceText, inputs: texts.map((value) => [value]) },
  'keyed-rows': { call: keyedRows, inputs: keyedInputs },
  // Last, because its page takes the document away when a case is over.
  ...rowDrag,
  ...externalIssueLinks,
  ...afterSignInSaved,
};
