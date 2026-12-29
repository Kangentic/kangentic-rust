/**
 * What board-both.mjs asks both apps by message, for what no person's step reaches, and what an agent does to the board
 * through the app's own tool server. Each step gives the answers, or the words of the refusal, and what the page heard.
 *
 * Not asked: what starts an agent or a script, what opens another program (`attachment:open`), and what writes to the
 * clipboard (`artifacts:copy-picture`).
 */
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';
import { callTools } from './agent.mjs';

const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

/** Runs in the page: `steps` with the original's own names for the messages. */
async function askAll({ steps, given }) {
  const api = window.electronAPI;
  const answers = {};
  const kept = window.__asked ??= {};
  const ask = async (name, work) => {
    try {
      answers[name] = (await work()) ?? null;
    } catch (error) {
      answers[name] = `refused: ${error.message}`;
    }
    return answers[name];
  };
  await new Function('api', 'ask', 'kept', 'given', `return (${steps})({ api, ask, kept, given });`)(api, ask, kept, given);
  return answers;
}

/** Runs in the page: hears each push from now on. */
function listen(names) {
  const heard = window.__heard = [];
  for (const name of names) {
    const [group, method] = name.split('.');
    window.electronAPI[group][method]((...values) => heard.push([name, ...values]));
  }
}

const PUSHES = ['tasks.onAutoMoved', 'tasks.onCreatedByAgent', 'tasks.onUpdatedByAgent', 'tasks.onDeletedByAgent', 'tasks.onSessionResync',
  'tasks.onPrLinkChanged', 'tasks.onChangedInOtherWindow', 'tasks.onBulkDeleteProgress', 'swimlanes.onUpdatedByAgent', 'backlog.onChangedByAgent',
  'backlog.onLabelColorsChanged', 'localArtifacts.onChanged', 'localArtifacts.onDesignGuideChanged', 'localArtifacts.onSettingsRequested',
  'localArtifacts.onImportProgress', 'localArtifacts.onPublishEnded', 'localArtifacts.onBuildEnded', 'workflows.onChanged',
  'projects.onListChanged', 'projects.onPausedTasksChanged', 'boardConfig.onBoardProfilesChanged', 'boardConfig.onPromptsChanged'];

/** Two programs may send one push once more or less, so each counts once, in no order. */
const heardSince = (page) => page.evaluate(() => {
  // Ids differ in each run, so the order leaves them out.
  const plain = (text) => text.replace(/[0-9a-f]{8}-[0-9a-f-]{27}|(?<="artifactId":")[a-z0-9]{12}/g, '');
  const texts = [...new Set(window.__heard.map((one) => JSON.stringify(one)))];
  const heard = texts.sort((one, other) => (plain(one) < plain(other) ? -1 : 1)).map((one) => JSON.parse(one));
  window.__heard.length = 0;
  return heard;
});

const by = (steps, given = {}) => async (hand, run) => {
  const answers = await hand.page.evaluate(askAll, { steps: steps.toString(), given: { png: PNG, nowhere: path.join(run.project, 'none.png'), ...given } });
  await sleep(1200);
  return { answers, heard: await heardSince(hand.page) };
};

/** Calls the tools of the app's server as an agent of the project does. */
const byAgent = (calls) => async (hand, run) => {
  const answers = await callTools(run, calls);
  await sleep(2500);
  return { answers, heard: await heardSince(hand.page) };
};

export const MESSAGES = [
  ['listening', async (hand, run) => { await run.giveBridge(); await hand.page.evaluate(listen, PUSHES); }],
  ['tasks', by(async ({ api, ask, kept }) => {
    kept.project = await ask('the open project', () => api.projects.getCurrent());
    kept.lanes = Object.fromEntries((await api.swimlanes.list()).map((lane) => [lane.name, lane.id]));
    const make = (title, more = {}) => ask(`make ${title}`, () => api.tasks.create({ title, description: '', swimlane_id: kept.lanes['To Do'], useWorktree: false, ...more }));
    kept.one = (await make('One', { labels: ['bug'], priority: 2 })).id;
    kept.two = (await make('Two')).id;
    kept.three = (await make('Three')).id;
    await ask('an empty title', () => api.tasks.create({ title: '', description: '', swimlane_id: kept.lanes['To Do'] }));
    await ask('a column that is not there', () => api.tasks.create({ title: 'Lost', description: '', swimlane_id: 'none' }));
    await ask('finish one', () => api.tasks.move({ taskId: kept.three, targetSwimlaneId: kept.lanes.Done, targetPosition: 0 }));
    await ask('the finished ones', () => api.tasks.listArchived());
    await ask('one of them', () => api.tasks.listArchivedPreview(1));
    await ask('restore one that is not finished', () => api.tasks.unarchive({ id: kept.one, targetSwimlaneId: kept.lanes.Testing }));
    await ask('change one that is not there', () => api.tasks.update({ id: 'none', title: 'x' }));
    await ask('delete one that is not there', () => api.tasks.delete('none'));
    await ask('what starts now', () => api.tasks.getSpawnProgress());
    await ask('a conversation that is gone', () => api.tasks.takeConversationExpired(kept.project.id));
    await ask('checks of no pull request', () => api.tasks.listPrChecks(kept.one));
    await ask('send no checks', () => api.tasks.sendPrChecks(kept.one));
    await ask('the paused tasks', () => api.projects.pausedTasks());
    await ask('the tasks', () => api.tasks.list());
  })],
  ['the files of a task', by(async ({ api, ask, kept, given }) => {
    await ask('add', () => api.attachments.add({ task_id: kept.one, filename: 'a b.png', data: given.png, media_type: 'image/png' }));
    await ask('add the same name', () => api.attachments.add({ task_id: kept.one, filename: 'a b.png', data: given.png, media_type: 'image/png' }));
    await ask('a name that leads out', () => api.attachments.add({ task_id: kept.one, filename: '../../out.txt', data: 'aGk=', media_type: 'text/plain' }));
    await ask('to no task', () => api.attachments.add({ task_id: 'none', filename: 'x.txt', data: 'aGk=', media_type: 'text/plain' }));
    const all = await ask('all', () => api.attachments.list(kept.one));
    await ask('read', () => api.attachments.getDataUrl(all[0].id));
    await ask('take one away', () => api.attachments.remove(all[0].id));
    await ask('take it away again', () => api.attachments.remove(all[0].id));
    await ask('read what is gone', () => api.attachments.getDataUrl(all[0].id));
    const item = await ask('an item of the backlog', () => api.backlog.create({ title: 'Later', description: 'Not now' }));
    const file = await ask('its file', () => api.backlogAttachments.add({ backlog_task_id: item.id, filename: 'c.txt', data: 'aGk=', media_type: 'text/plain' }));
    await ask('its files', () => api.backlogAttachments.list(item.id));
    await ask('its file read', () => api.backlogAttachments.getDataUrl(file.id));
    await ask('its file gone', () => api.backlogAttachments.remove(file.id));
    await ask('several gone', () => api.backlog.bulkDelete([item.id, 'none']));
  })],
  ['a workflow', by(async ({ api, ask, kept }) => {
    const at = kept.project.id;
    const made = await ask('new', () => api.workflows.create(at));
    kept.workflow = made.id ?? made.workflow?.id;
    const flow = kept.workflow;
    const keys = [];
    for (const title of ['First', 'Second', 'Third']) {
      const view = await ask(`add ${title}`, () => api.workflows.addTask(at, flow, { title, description: `Do ${title}`, labels: ['bug'], priority: 1 }));
      const now = await api.workflows.get(at, flow);
      keys.push((view.key ?? now.tasks?.at(-1)?.key));
    }
    await ask('an empty title', () => api.workflows.addTask(at, flow, { title: ' ' }));
    await ask('link', () => api.workflows.setLink(at, flow, keys[0], keys[1], true));
    await ask('another link', () => api.workflows.setLink(at, flow, keys[1], keys[2], true));
    await ask('a circle', () => api.workflows.setLink(at, flow, keys[2], keys[0], true));
    await ask('to itself', () => api.workflows.setLink(at, flow, keys[0], keys[0], true));
    await ask('take a link away', () => api.workflows.setLink(at, flow, keys[0], keys[1], false));
    await ask('where it waits', () => api.workflows.setWait(at, flow, keys[0], [kept.lanes['Code Review']]));
    await ask('waits nowhere', () => api.workflows.setWait(at, flow, keys[0], []));
    await ask('waits where no column is', () => api.workflows.setWait(at, flow, keys[0], ['none']));
    await ask('its route', () => api.workflows.setRoute(at, flow, keys[1], [kept.lanes.Executing, kept.lanes.Testing]));
    await ask('its plan', () => api.workflows.setTaskPlanApproval(at, flow, keys[1], 'automatic'));
    await ask('its places', () => api.workflows.setPositions(at, flow, keys.map((key, place) => ({ key, x: place * 100.5, y: 20 }))));
    await ask('a name', () => api.workflows.rename(at, flow, 'Named'));
    await ask('pause what never started', () => api.workflows.pause(at, flow));
    await ask('pause an agent that is not there', () => api.workflows.agentPause(at, flow));
    await ask('get', () => api.workflows.get(at, flow));
    await ask('get one that is not there', () => api.workflows.get(at, 'none'));
    await ask('what was replaced', () => api.workflows.listSupersessions(at));
    await ask('a task away', () => api.workflows.removeTask(at, flow, keys[2]));
    await ask('all', () => api.workflows.listAll());
  })],
  ['artifacts', by(async ({ api, ask, kept, given }) => {
    const all = api.localArtifacts;
    const at = kept.project.id;
    const canvas = await ask('a canvas', () => all.newCanvas(kept.one, at));
    const picture = await ask('a picture brought in', () => all.importFile(kept.one, { fileName: 'one.png', dataBase64: given.png }, at));
    await ask('a file of no kind it knows', () => all.importFile(kept.one, { fileName: 'one.zip', dataBase64: 'aGk=' }, at));
    await ask('a file that is not there', () => all.importFile(kept.one, { fileName: 'none.png', sourcePath: given.nowhere }, at));
    await ask('stop what is over', () => all.cancelImport('import-1', at));
    await ask('publishing', () => all.publishing(kept.one, at));
    await ask('publish buttons', () => all.showPublishButtons([]));
    await ask('a version that is not there', () => all.deleteVersion(kept.one, canvas.id, 7, at));
    await ask('the versions before', () => all.deletePreviousVersions(kept.one, canvas.id, 1, at));
    await ask('an original that is no page', () => all.snapshotOriginal(kept.one, 'not an address', at));
    await ask('an original of nothing', () => all.retakeOriginal(kept.one, 'none', at));
    await ask('of a task that is not there', () => all.list('none', at));
    const mine = [{ id: 'added-1', at: '2026-01-02T03:04:05.000Z', text: 'Blue only.', after: null }];
    await ask('the design guide', () => all.saveDesignGuide({ opened: [], changes: mine }));
    await ask('the design guide again, from an old copy', () => all.saveDesignGuide({ opened: [], changes: [] }));
    await ask('all', () => all.list(kept.one, at));
    await ask('gone', () => all.delete(kept.one, picture.id, at));
    await ask('gone again', () => all.delete(kept.one, picture.id, at));
    await ask('what is left', () => all.list(kept.one, at));
  })],
  ['the settings of artifacts, from another window', by(async ({ api, ask }) => ask('open', () => api.localArtifacts.openSettings()))],
  ['the settings are open', async (hand) => { await sleep(500); await hand.key('Escape'); await sleep(500); }],
  ['an agent makes, changes and moves', byAgent([
    ['make', 'kangentic_create_task', { title: 'By an agent', description: 'It said so', labels: ['bug'], priority: 3 }],
    ['make in a column', 'kangentic_create_task', { title: 'In Testing', description: 'Straight there', column: 'Testing' }],
    ['no title', 'kangentic_create_task', { description: 'x' }],
    ['find', 'kangentic_find_task', { query: 'By an agent' }],
    ['the tasks', 'kangentic_list_tasks', {}],
    ['change', 'kangentic_update_task', { taskId: '1', title: 'One, renamed', appendDescription: 'And more' }],
    ['change what is not there', 'kangentic_update_task', { taskId: '99', title: 'x' }],
    ['move', 'kangentic_move_task', { taskId: '2', column: 'Code Review' }],
    ['move nowhere', 'kangentic_move_task', { taskId: '2', column: 'Nowhere' }],
    ['the columns', 'kangentic_list_columns', {}],
    ['the board', 'kangentic_board_summary', {}],
  ])],
  ['an agent changes columns, prompts and the backlog', byAgent([
    ['a column', 'kangentic_create_column', { name: 'Fresh', color: '#123456' }],
    ['change it', 'kangentic_update_column', { column: 'Fresh', name: 'Fresher', autoSpawn: false }],
    ['a prompt', 'kangentic_create_prompt', { name: 'Again', message: 'Do it again' }],
    ['a profile', 'kangentic_create_board_profile', { name: 'Slow' }],
    ['an item for later', 'kangentic_create_task', { title: 'Much later', description: '', column: 'Backlog' }],
    ['the backlog', 'kangentic_list_backlog', {}],
    ['two more', 'kangentic_create_task', { title: 'Later one', description: 'x' }],
    ['a label with a color', 'kangentic_create_task', { title: 'Colored', description: '', labels: ['bug', { name: 'fresh', color: '#ff8800' }] }],
    ['another order', 'kangentic_reorder_tasks', { column: 'To Do', taskIds: ['Later one', 'By an agent'] }],
    ['a task that is elsewhere', 'kangentic_reorder_tasks', { column: 'To Do', taskIds: ['1'] }],
  ])],
  ['an agent deletes', byAgent([
    ['a task', 'kangentic_delete_task', { taskId: '4' }],
    ['it again', 'kangentic_delete_task', { taskId: '4' }],
    ['the column', 'kangentic_delete_column', { column: 'Fresher' }],
  ])],
  ['the rest of a task and of a workflow', by(async ({ api, ask, kept }) => {
    const at = kept.project.id;
    const made = await ask('one with a worktree', () => api.tasks.create({ title: 'Has a worktree', description: '', swimlane_id: kept.lanes.Executing, useWorktree: false }));
    await ask('its worktree', () => api.tasks.switchBranch({ taskId: made.id, newBaseBranch: 'main', enableWorktree: true }));
    await ask('another base', () => api.tasks.switchBranch({ taskId: made.id, newBaseBranch: 'feature' }));
    await ask('a base that is not there', () => api.tasks.switchBranch({ taskId: made.id, newBaseBranch: 'nowhere' }));
    await ask('pull from its base', () => api.tasks.updateFromBase({ taskId: made.id }));
    await ask('pull with no worktree', () => api.tasks.updateFromBase({ taskId: kept.one }));
    await ask('a model', () => api.tasks.setRuntimeOverride({ taskId: made.id, model: 'opus' }));
    await ask('an effort', () => api.tasks.setRuntimeOverride({ taskId: made.id, effort: 'high' }));
    await ask('no model', () => api.tasks.setRuntimeOverride({ taskId: made.id, model: null }));
    await ask('a model for no task', () => api.tasks.setRuntimeOverride({ taskId: 'none', model: 'opus' }));
    await ask('its view', () => api.tasks.setDetailViewState(made.id, { dividerRatio: 0.4, changesOpen: true }));
    await ask('no view', () => api.tasks.setDetailViewState(kept.one, null));
    await ask('its pull request', () => api.tasks.resolvePr(made.id));
    await ask('no issue', () => api.tasks.resolveIssueLink('not an issue', at, made.id));
    await ask('nothing for an issue', () => api.tasks.resolveIssueLink(' ', at, null));
    await ask('a comment', () => api.tasks.sendChangesComment(made.id, { file: 'src/one.ts', lines: '1', view: 'working', commit: null, diff: '-a\n+b', comment: 'Why?' }));
    const prompts = await api.boardConfig.getPrompts(kept.project.path);
    await ask('a saved prompt', () => api.tasks.sendBoardPrompt(made.id, prompts.find((one) => one.name === 'Again').id));
    await ask('a prompt that is not there', () => api.tasks.sendBoardPrompt(made.id, 'none'));
    const several = [];
    for (const title of ['Many 1', 'Many 2', 'Many 3']) several.push((await api.tasks.create({ title, description: '', swimlane_id: kept.lanes['To Do'], useWorktree: false })).id);
    for (const taskId of several) await api.tasks.move({ taskId, targetSwimlaneId: kept.lanes.Done, targetPosition: 0 });
    await ask('two restored', () => api.tasks.bulkUnarchive([several[0], several[1]], kept.lanes.Testing));
    await ask('two deleted, and one that is not there', () => api.tasks.bulkDelete([several[1], several[2], 'none']));
    const flow = (await ask('another workflow', () => api.workflows.create(at, null))).id;
    await ask('a task of it', () => api.workflows.addTask(at, flow, { title: 'Of it', description: '' }));
    const { key } = (await api.workflows.get(at, flow)).tasks[0];
    await ask('changed', () => api.workflows.updateTask(at, flow, key, { title: 'Of it, changed', priority: 3 }));
    await ask('cards that can join', () => api.workflows.listJoinCandidates(at, flow, at));
    await ask('a card to wait for', () => api.workflows.addCardBlocker(at, flow, key, at, kept.one));
    await ask('the list', () => api.workflows.list(at));
    await ask('the runs of its automations', () => api.automations.runsForTask(made.id, at));
    await ask('deleted', () => api.workflows.delete(at, flow, {}));
    await ask('deleted again', () => api.workflows.delete(at, flow, {}));
  })],
  // compare-columns.mjs signs in at a server of its own. This is the rest: nobody is signed in, and nothing is sent.
  ['the sign-ins of other boards', by(async ({ api, ask }) => {
    const { asana, linear, trello, ...others } = api.backlog;
    for (const [name, one] of Object.entries({ linear, trello, jira: others.jira, gitlab: others.gitlab, bitbucket: others.bitbucket })) {
      await ask(`${name}: show a sign-in again that is not there`, () => one.reopenSignIn());
      await ask(`${name}: stop a sign-in that is not there`, () => one.cancelSignIn());
    }
    for (const token of ['', 'too short']) await ask(`asana: '${token}'`, () => asana.setPat({ token }));
    for (const apiKey of [' ', 'with a space']) await ask(`linear: '${apiKey}'`, () => linear.setApiKey({ apiKey }));
    await ask('linear: teams', () => linear.listTeams());
    await ask('trello: no key', () => trello.connect({ kind: 'own-key', apiKey: '', token: '' }));
    await ask('trello: no token', () => trello.connect({ kind: 'own-key', apiKey: 'key', token: ' ' }));
    await ask('trello: approve with no key', () => trello.openApproval({ kind: 'own-key', apiKey: '' }));
    await ask('trello: boards', () => trello.listBoards());
    await ask('asana: sign out', () => asana.clearCredential());
    await ask('trello: sign out', () => trello.clearCredential());
  })],
];
