// The settings and kangentic.json. The board files belong to a project that is not the open one, so every read goes to
// the disk. The manager is an ephemeral one, or each read would first ask the global database where the project is.
import fs from 'node:fs';
import path from 'node:path';
import { BoardConfigManager } from '../../../src/main/config/board-config-manager';
import { ConfigManager } from '../../../src/main/config/config-manager';
import { PATHS } from '../../../src/main/config/paths';
import type { AppConfig, BoardProfile } from '../../../src/shared/types';
import { newFolder } from '../board';
import { caseFrom, inputFolder, read, speedCase } from '../kit';

const project = path.join(newFolder(), 'one');
const place = (name: string, file: string): void => { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.copyFileSync(path.join(inputFolder, name), file); };
place('config.json', PATHS.configFile);
place('project.json', path.join(project, '.kangentic/config.json'));
for (const name of ['kangentic.json', 'kangentic.local.json']) place(name, path.join(project, name));

const { profiles } = JSON.parse(read('kangentic.json')) as { profiles: BoardProfile[] };
const written = JSON.stringify;
/** The file without the mark of who wrote it, which is made of the computer's name. */
const boardFile = (): string => fs.readFileSync(path.join(project, 'kangentic.json'), 'utf8').replace(/\n\s*"_modifiedBy".*/, '');

export default (async (): Promise<void> => {
  await caseFrom('load the settings', () => new ConfigManager(), (manager) => manager.load(), written);
  const settings = new ConfigManager();
  // The first call reads the files, and the kit sizes its groups by the first call it sees.
  settings.getEffectiveConfig(project);
  await speedCase('the settings that hold without a project', () => settings.getEffectiveConfig(), written);
  await speedCase('the settings that hold in a project', () => settings.getEffectiveConfig(project), written);
  let saves = 0;
  await caseFrom('save one setting', () => { saves += 1; return { theme: saves % 2 ? 'light' : 'night' } as Partial<AppConfig>; }, (change) => settings.save(change), (saved) => `${saved} ${fs.readFileSync(PATHS.configFile, 'utf8')}`);

  const board = new BoardConfigManager({ ephemeral: true });
  await speedCase('read kangentic.json for its base branch', () => board.getDefaultBaseBranchForPath(project), String);
  await speedCase('read kangentic.json for its profiles', () => board.getBoardProfiles(project), written);
  const choices = [profiles.slice(1), profiles];
  let writes = 0;
  await caseFrom('write kangentic.json with other profiles', () => { writes += 1; return structuredClone(choices[(writes + 1) % 2]); }, (chosen) => board.setBoardProfiles(chosen, project), boardFile);
})();
