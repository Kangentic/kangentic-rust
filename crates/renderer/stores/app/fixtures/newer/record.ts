// What the stores of 0.77.0 do that those of 0.74.0 do not. Record it with `--original` and a clone of that version.
import '../record/window';
import type { Data, Scenario, Step } from '../record/stage';
import { playOn } from '../record/stage';
import { opened, projectScenarios, projectStores } from '../record/projects';
import { settingsStores } from '../record/settings';
import { smallStores } from '../record/small-stores';

const deletion = projectScenarios.projects.find((scenario) => scenario.about.startsWith('the open project is deleted'));
if (deletion === undefined) throw new Error('The recording of a deleted project is gone.');

const settings = [
  { openBoardByProject: { alpha: 'board-1', beta: 'board-2' }, foldedProjects: ['beta', 'alpha'] },
  { openBoardByProject: { beta: 'board-2' }, foldedProjects: ['beta'] },
];

const board = (id: string, more: Data = {}): Data => ({ id, name: id, isHome: false, taskCount: 0, ...more });
const two = { boards: [board('work', { name: null, isHome: true, taskCount: 3 }), board('bugs')], boardIdByTaskId: { 'task-1': 'bugs' } };
const one = { boards: [board('home', { name: null, isHome: true })], boardIdByTaskId: {} };
const apply = (boards: Data): Step => ({ do: 'projects.applyProjectBoards', with: [boards] });
const boards: Scenario = {
  about: 'the boards of every project, and only what changed is new',
  before: opened(),
  steps: [
    { do: 'projects.loadProjectBoards' },
    { answer: 'projectBoards.list', value: { alpha: two, beta: one } },
    apply({ alpha: two, beta: one }),
    apply({ alpha: { ...two, boardIdByTaskId: {} }, beta: one }),
    { do: 'projects.loadProjectBoards' },
    { fail: 'projectBoards.list', message: 'Error: database is locked' },
    apply({ beta: one }),
  ],
};

const change = (name: string, ...given: unknown[]): Step => ({ do: `projects.${name}`, with: given });
const read = (boards: Data): Step => ({ answer: 'projectBoards.list', value: boards });
const made = { id: 'bugs', name: 'Bugs', position: 1, is_home: false, created_at: '2026-01-01T00:00:00.000Z' };
const changes: Scenario = {
  about: 'a board is made, renamed, moved and deleted, and the boards are read after each',
  before: [...opened(), apply({ alpha: one, beta: one })],
  steps: [
    change('createBoard', 'alpha', { name: 'Bugs', sourceBoardId: 'home' }),
    { answer: 'projectBoards.create', value: { board: made, namedFirstBoard: true, notes: [], notSavedReason: null } },
    read({ alpha: two, beta: one }),
    change('createBoard', 'alpha', { name: 'Bugs' }),
    { fail: 'projectBoards.create', message: 'Error: A board named "Bugs" already exists.' },
    change('renameBoard', 'alpha', 'bugs', 'Fixes'),
    { answer: 'projectBoards.rename', value: { board: { ...made, name: 'Fixes' }, notSavedReason: 'The file is read-only.' } },
    { fail: 'projectBoards.list', message: 'Error: database is locked' },
    change('renameBoard', 'alpha', 'gone', 'Fixes'),
    { fail: 'projectBoards.rename', message: 'Error: gone' },
    change('reorderBoards', 'alpha', ['bugs', 'gone', 'work']),
    { answer: 'projectBoards.reorder', value: { notSavedReason: null } },
    read({ alpha: { ...two, boards: [...two.boards].reverse() }, beta: one }),
    change('reorderBoards', 'alpha', ['work', 'bugs']),
    { fail: 'projectBoards.reorder', message: 'Error: busy' },
    read({ alpha: { ...two, boards: [...two.boards].reverse() }, beta: one }),
    change('reorderBoards', 'gamma', ['home']),
    { answer: 'projectBoards.reorder', value: { notSavedReason: null } },
    { fail: 'projectBoards.list', message: 'Error: database is locked' },
    change('deleteBoard', 'alpha', 'bugs'),
    { answer: 'projectBoards.delete', value: { deleted: false, block: { kind: 'tasks-added' }, deletedTaskCount: 2 } },
    read({ alpha: two, beta: one }),
    change('deleteBoard', 'alpha', 'bugs'),
    { answer: 'projectBoards.delete', value: { deleted: true, notSavedReason: null } },
    read({ alpha: one, beta: one }),
    change('deleteBoard', 'alpha', 'work'),
    { fail: 'projectBoards.delete', message: 'Error: database is locked' },
  ],
};

const kept: Scenario = {
  about: 'the board a project was left on and its fold are saved, and only when they change',
  steps: [
    { do: 'config.setOpenBoard', with: ['alpha', 'work'] },
    { do: 'config.setOpenBoard', with: ['alpha', 'work'] },
    { do: 'config.setOpenBoard', with: ['beta', 'home'] },
    { do: 'config.setOpenBoard', with: ['alpha', 'bugs'] },
    { do: 'config.setProjectFolded', with: ['alpha', false] },
    { do: 'config.setProjectFolded', with: ['alpha', true] },
    { do: 'config.setProjectFolded', with: ['alpha', true] },
    { do: 'config.setProjectFolded', with: ['beta', true] },
    { do: 'config.setProjectFolded', with: ['alpha', false] },
  ],
};

export default {
  'board-settings': { call: playOn(settingsStores), inputs: [[kept]] },
  'project-boards': { call: playOn(projectStores), inputs: [[boards]] },
  'changed-boards': { call: playOn(projectStores), inputs: [[changes]] },
  'deleted-project': {
    call: playOn({ ...smallStores, ...settingsStores, ...projectStores }),
    inputs: settings.map((kept) => [{ ...deletion, about: 'a deleted project goes out of what is kept of its boards', settings: kept }]),
  },
};
