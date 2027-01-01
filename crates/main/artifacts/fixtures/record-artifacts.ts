// What the artifacts and the Design agent work out for themselves: texts, ids, folders and links.
import { collapseTenantLabels, unrecognisedArtifactDomain } from '../../../../src/main/artifacts/artifact-domain-report';
import { closeArtifactsView, saveArtifactsOpen } from '../../../../src/main/artifacts/artifacts-view-state';
import { DESIGN_AGENT_PROMPT, DESIGN_AGENT_REMINDER } from '../../../../src/main/artifacts/design-agent-prompt';
import { GUIDE_REPLACES, designGuideBlock, guideInText, withOneGuide } from '../../../../src/main/artifacts/design-guide-block';
import { saveAgentGuideChange, saveEditedDesignGuide } from '../../../../src/main/artifacts/design-guide-store';
import { noteIdOf } from '../../../../src/main/artifacts/design-note-id';
import * as roles from '../../../../src/main/artifacts/design-roles';
import { agentRunFolderFor, drawingFolderFor } from '../../../../src/main/artifacts/drawing-folder';
import { localArtifactEvents } from '../../../../src/main/artifacts/local/local-artifact-service';
import { applyGuideChanges, guideChangesFromText } from '../../../../src/shared/artifacts/design-guide-changes';
import { DEFAULT_DESIGN_GUIDE_RULES } from '../../../../src/shared/artifacts/design-guide';
import type { DesignGuideChange } from '../../../../src/shared/types';

const NOW = '2026-11-24T23:30:05.007Z';
const ROLES: roles.DesignRole[] = ['drawer', 'task_agent', 'outside', 'unset'];

function refusals(displayId: number, reference: string) {
  const table = roles.DESIGN_SEND_REFUSALS as unknown as Record<string, unknown>;
  return Object.fromEntries(Object.entries(table).map(([name, refusal]) => [
    name,
    typeof refusal === 'function' ? refusal(name === 'notYourTask' ? reference : displayId) : refusal,
  ]));
}

function textsOf(role: roles.DesignRole) {
  return {
    routes: roles.routesDesigns(role),
    instructions: roles.designInstructionsLine(role),
    routing: [roles.artifactRoutingLine(role, false), roles.artifactRoutingLine(role, true), roles.readRoutingLine(role)],
    tools: roles.artifactToolTexts(role),
    send: [roles.sendDescriptionLead(role), roles.sendAgentParameter(role), roles.sendTaskIdParameter(role)],
    notes: roles.notesDescription(role),
    guide: [roles.designGuideDescription(role, false), roles.designGuideDescription(role, true)],
  };
}

/** One write to a window's saved layout, and what the app was told. */
function viewState(saved: string | null, artifactId: string | null) {
  const writes: string[] = [];
  const events: unknown[] = [];
  const tasks = {
    getById: () => ({ detail_view_state: saved }),
    setDetailViewState: (_taskId: string, state: string) => { writes.push(state); },
  } as unknown as Parameters<typeof saveArtifactsOpen>[0];
  const listener = (event: unknown) => { events.push(event); };
  localArtifactEvents.on('changed', listener);
  if (artifactId === null) closeArtifactsView(tasks, 'project-1', 'task-1');
  else saveArtifactsOpen(tasks, 'task-1', artifactId);
  localArtifactEvents.off('changed', listener);
  return { state: writes.at(-1) ?? saved, events };
}

/** The settings and the window an edit of the design guide goes to. */
function guideStore(stored: DesignGuideChange[] | undefined, persists: boolean) {
  const saved: unknown[] = [];
  const sent: unknown[] = [];
  const context = {
    configManager: {
      load: () => ({ artifacts: { designGuideChanges: stored } }),
      save: (partial: unknown) => { saved.push(partial); return persists; },
    },
    mainWindow: { isDestroyed: () => false, webContents: { send: (...args: unknown[]) => { sent.push(args); } } },
  } as unknown as Parameters<typeof saveEditedDesignGuide>[0];
  return { context, saved, sent };
}

function editGuide(stored: DesignGuideChange[], raw: unknown, persists = true) {
  const { context, saved, sent } = guideStore(stored, persists);
  const answer = saveEditedDesignGuide(context, raw, new Date(NOW));
  return { answer, saved, sent };
}

function agentChange(stored: DesignGuideChange[], added: DesignGuideChange, persists: boolean, taskId?: string) {
  const { context, saved, sent } = guideStore(stored, persists);
  const answer = saveAgentGuideChange(context, 'Added "Be brief"', (current) => [...current, added], taskId);
  return { answer, saved, sent };
}

const guideText = applyGuideChanges(DEFAULT_DESIGN_GUIDE_RULES, []);
const changesTo = (text: string) => guideChangesFromText(DEFAULT_DESIGN_GUIDE_RULES, text, [], '2026-11-20T08:00:00.000Z');
const agentsRule = changesTo(`${guideText}\n- Show the caf\u00e9 menu first \u{1f600}.`);
const ownersRule = changesTo(`${guideText}\n- Keep it to one page.`);
const withoutFirst = changesTo(guideText.split('\n').slice(1).join('\n'));

const guide = 'Rules:\n- One.\n- Two "quoted".';
const block = designGuideBlock(guide);
const other = designGuideBlock('- Only this.');
/** A block from before each one named its version. */
const olderBlock = `<design_guide>\n${GUIDE_REPLACES}\n${guide}\n</design_guide>`;
const crlf = block.replaceAll('\n', '\r\n');

const folders = (worktree_path: string | null, projectPath: string) => {
  const task = { id: 'task-1', worktree_path };
  return { runs: agentRunFolderFor(task, projectPath), draws: drawingFolderFor(task, projectPath) };
};

const claude = 'https://claude.ai/public/artifacts/0b5e7f7e-1111-4222-8333-444455556666';
const figma = 'https://www.figma.com/design/AbCdEf123456/Board?node-id=1-2';

/** Recorded below `newer/`: the words changed after 0.74.0. */
export const guideTexts = {
  'design-role-texts': { call: textsOf, inputs: ROLES.map((role) => [role]) },
  'design-guide-block': { call: designGuideBlock, inputs: [[guide], [''], ['one line \u{1f600}'], ['a\r\nb\r\n'], ['<design_guide> </Design_Guide> <design_guide a="1"> <design_guides> </design_guide2> <design_guide_x> <design_guide-x> <design_guide\u00e9> < design_guide <']] },
  'one-design-guide': {
    call: withOneGuide,
    inputs: [
      [[]],
      [['no guide', '']],
      [[block]],
      [[`${block}\n\nDraw the board.`, `${block}\n\nDraw the list.`]],
      [[`${block}\n\nfirst`, `${other}\n\nsecond`, `${block}\n\nthird`]],
      [['before', `intro\n\n${block}\n\nafter`, block]],
      [[`${crlf}\r\n\r\nfirst`, `${block}\n\nsecond`]],
      [[`${block}${block}`, `${block}`]],
      [[`${block.slice(0, -5)}`, block]],
    ],
  },
  'guide-in-text': {
    call: guideInText,
    inputs: [[''], ['no guide'], [block], [`intro\n\n${block}\n\nafter`], [crlf], [`${other}\n${block}`], [block.slice(0, -5)], [designGuideBlock('')], [olderBlock], [olderBlock.replace('\n- One', '\nGuide version: 0123ABCD\n- One')], [block.replace(/Guide version: .{8}/, 'Guide version: 0123456')], [designGuideBlock('caf\u00e9 \u{1f600}')]],
  },
  'design-guide-agent-change': {
    call: agentChange,
    inputs: [[[], agentsRule[0], true], [[], agentsRule[0], true, 'task-1'], [ownersRule, agentsRule[0], false]],
  },
};

export default {
  'design-role-of': {
    call: roles.designRoleOf,
    inputs: [true, false].flatMap((isDesignAgent) => [true, false].flatMap((designAgentSet) => [true, false].map((hasOwnTask) => [{ isDesignAgent, designAgentSet, hasOwnTask }]))),
  },
  'design-role-missing': {
    call: () => [roles.routesDesigns(null), roles.artifactRoutingLine(null, true), roles.readRoutingLine(undefined), roles.notesDescription(undefined)],
    inputs: [[]],
  },
  'design-role-constants': {
    call: () => [
      roles.DESIGN_SEND, roles.TASK_AGENT_SEND, roles.NOTES_TOOL, roles.DESIGN_GUIDE_TOOL,
      roles.ARTIFACT_ROUTING_LINE, roles.DESIGN_SAVED_ROUTING_LINE, roles.READ_ROUTING_LINE,
      roles.OUTSIDE_ARTIFACT_ROUTING_LINE, roles.OUTSIDE_DESIGN_SAVED_ROUTING_LINE, roles.OUTSIDE_READ_ROUTING_LINE,
      roles.TASK_AGENT_SAVE_DESCRIPTION, roles.OUTSIDE_SAVE_DESCRIPTION, roles.NOTES_DESCRIPTION,
      roles.NOTES_FOR_EVALUATION_PARAMETER, roles.SEND_FOR_EVALUATION_PARAMETER,
      DESIGN_AGENT_PROMPT, DESIGN_AGENT_REMINDER, GUIDE_REPLACES,
    ],
    inputs: [[]],
  },
  'design-send-refusals': { call: refusals, inputs: [[42, '42'], [7, 'a "name"']] },
  'design-send-reply': { call: roles.designSendReply, inputs: [[42, 'delivered'], [42, 'after_turn'], [1, 'starting']] },
  'notes-relay-reply': { call: roles.notesRelayReply, inputs: [[42, 3, 'Board "caf\u00e9"', false], [42, 1, '', true]] },
  'design-note-id': {
    call: noteIdOf,
    inputs: [['artifact-1', 'Make it wider'], ['artifact-1', '  Make it wider\n\u00a0\ufeff'], ['artifact-2', 'Make it wider'], ['', ''], ['artifact-1', 'caf\u00e9 \u{1f600}\r\nline']],
  },
  'drawing-folder-linux': {
    call: folders,
    platform: 'linux',
    inputs: [[null, '/repos/app'], ['/repos/app/.kangentic/worktrees/7', '/repos/app'], [null, '/repos/app/.kangentic/worktrees/7'], ['', '/repos/app'], ['/repos/a/../b/', '/repos/app']],
  },
  'drawing-folder-windows': {
    call: folders,
    platform: 'win32',
    inputs: [[null, 'C:\\repos\\app'], ['C:/repos/app/.kangentic/worktrees/7', 'C:\\repos\\app'], [null, 'C:\\repos\\app\\.kangentic\\worktrees\\7'], ['', 'C:\\repos\\app']],
  },
  'unrecognised-artifact-domain': {
    call: unrecognisedArtifactDomain,
    inputs: [
      '', 'not a link', claude, figma, 'https://example.com/x', 'https://www.Example.com./x', 'https://www.www.example.com', 'http://localhost:3000', 'http://192.168.1.4/x', 'http://10.0.0.1', 'https://printer.local/x',
      'https://b\u00fccher.example/x', 'ftp://example.com/x', 'file:///C:/x', 'https://user:pass@design.example.co.uk:8443/x?y#z', 'http://[::1]/', 'http://[2001:db8::1]/', 'https://intranet/x', 'https://claude.ai/settings', 'https://8.8.8.8/x',
    ].map((link) => [link]),
  },
  'collapse-tenant-labels': {
    call: collapseTenantLabels,
    inputs: ['', 'example', 'example.com', 'acme.sharepoint.com', 'a.b.c.example.com', 'example.co.uk', 'acme.example.co.uk', 'co.uk', 'shop.example.com.au', 'x.example.co.jp', '8.8.8.8'].map((host) => [host]),
  },
  'artifacts-view-state': {
    call: viewState,
    inputs: [
      null, '', '{}', 'null', '[]', '"text"', '7', '{broken',
      '{"artifactsOpen":true,"width":0.5}', '{"changesOpen":true,"browserOpen":true,"later":{"b":1,"a":[1.0,2.50]}}',
      '{"artifactsSelected":"old","artifactsOpen":false,"title":"caf\u00e9 \u{1f600}"}', '{"artifactsOpen":0}', '{"artifactsOpen":""}', '{"artifactsOpen":"yes","10":1,"2":2}', '{"artifactsOpen":null}', '{"artifactsOpen":[]}',
    ].flatMap((saved) => [[saved, 'artifact-1'], [saved, null]]),
  },
  'design-guide-edit': {
    call: editGuide,
    inputs: [
      [[], { opened: [], changes: ownersRule }],
      [[], { opened: [], changes: ownersRule }, false],
      [agentsRule, { opened: agentsRule, changes: [] }],
      [agentsRule, { opened: [], changes: ownersRule }],
      [agentsRule, { opened: [], changes: withoutFirst }],
      [agentsRule, { opened: agentsRule, changes: [...agentsRule, ...ownersRule] }],
      [[], null],
      [[], 'text'],
      [[], {}],
      [[], { opened: [] }],
      [[], { opened: {}, changes: [] }],
      [[], { opened: [], changes: [{ kind: 'nothing' }] }],
      [[], { opened: ['x'], changes: [] }],
      [[], { opened: [null], changes: [] }],
    ],
  },
};
