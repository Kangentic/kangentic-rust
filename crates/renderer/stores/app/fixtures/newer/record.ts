// What the stores of 0.77.0 do that those of 0.74.0 do not. Record it with `--original` and a clone of that version.
import '../record/window';
import { playOn } from '../record/stage';
import { projectScenarios, projectStores } from '../record/projects';
import { settingsStores } from '../record/settings';
import { smallStores } from '../record/small-stores';

const deletion = projectScenarios.projects.find((scenario) => scenario.about.startsWith('the open project is deleted'));
if (deletion === undefined) throw new Error('The recording of a deleted project is gone.');

const settings = [
  { openBoardByProject: { alpha: 'board-1', beta: 'board-2' }, foldedProjects: ['beta', 'alpha'] },
  { openBoardByProject: { beta: 'board-2' }, foldedProjects: ['beta'] },
];

export default {
  'deleted-project': {
    call: playOn({ ...smallStores, ...settingsStores, ...projectStores }),
    inputs: settings.map((kept) => [{ ...deletion, about: 'a deleted project goes out of what is kept of its boards', settings: kept }]),
  },
};
