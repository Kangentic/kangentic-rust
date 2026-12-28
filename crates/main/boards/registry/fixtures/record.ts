// Records which boards there are: boards/index.ts and board-registry.ts.
import { boardRegistry } from '../../../../../src/main/boards';
import type { ExternalSource } from '../../../../../src/shared/types';

const OWN_BOARDS: ExternalSource[] = ['github_issues', 'github_projects', 'linear', 'trello', 'obsidian_notes', 'obsidian_checklist', 'script'];

export default {
  'board-order': {
    call: (_every: string) => boardRegistry.list().map(({ id }) => id),
    inputs: [['every board']] as Array<[string]>,
  },
  'board-names': {
    call: (id: ExternalSource) => {
      const { displayName, icon, status } = boardRegistry.getOrThrow(id);
      return [displayName, icon, status];
    },
    inputs: OWN_BOARDS.map((id) => [id] as [ExternalSource]),
  },
};
