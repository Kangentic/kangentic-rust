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
  'deleted-project': {
    call: playOn({ ...smallStores, ...settingsStores, ...projectStores }),
    inputs: settings.map((kept) => [{ ...deletion, about: 'a deleted project goes out of what is kept of its boards', settings: kept }]),
  },
};
