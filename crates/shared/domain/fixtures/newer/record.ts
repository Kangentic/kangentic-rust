// What the desktop app at d1b1d8652 answers, which is newer than 0.74.0. Record it with `--original <clone>`.
import { namedShellIdOf } from '../../../../../src/main/activity-engine/background-shell/looks-like-shell-id';
import type { SessionEvent } from '../../../../../src/shared/types';
import { windowSurfaces } from '../record/windows';

const details: Partial<SessionEvent>[] = [
  {}, { detail: '' }, { detail: 'bash_1-2' }, { detail: 'npm run dev' }, { detail: 'x'.repeat(65) },
  ...[true, false].flatMap((detailIsCommand) => [{ detailIsCommand }, { detail: 'make', detailIsCommand }, { detail: 'npm run dev', detailIsCommand }]),
];

export default {
  ...windowSurfaces,
  'named-shell-id': {
    call: (event: SessionEvent) => namedShellIdOf(event) ?? null,
    inputs: details.map((fields): [SessionEvent] => [{ ts: 1, type: 'background_shell_start', ...fields } as SessionEvent]),
  },
};
