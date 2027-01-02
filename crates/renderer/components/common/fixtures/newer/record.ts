// What the desktop app draws in another way since 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
import { drawn } from '../../../../../../scripts/port-record-page';
import { createElement as h } from 'react';
import type { Swimlane } from '../../../../../../src/shared/types';
import { pieces } from '../record/pieces';
// @ts-expect-error 0.74.0 has no such file. The recorder takes it from the clone.
import { MoveToRows } from '../../../../../../src/renderer/components/board/MoveToRows';
import { ImagePreviewOverlay } from '../../../../../../src/renderer/components/dialogs/task-detail/ImagePreviewOverlay';

const lane = (id: string, name: string, more: Partial<Swimlane> = {}) => ({
  id, board_id: 'home', name, description: null, role: null, position: 0, color: '#3b82f6', icon: null, is_archived: false, is_ghost: false, permission_mode: null, auto_spawn: true, auto_command: null,
  auto_command_mode: 'immediate', first_message_enabled: true, first_message: null, first_message_filter: null, first_message_condition: null, plan_exit_target_id: null, plan_approval: 'manual',
  agent_override: null, model_override: null, effort_override: null, handoff_context: false, session_target: 'main', session_spawn_strategy: 'create_or_resume', max_agents: null, created_at: '', ...more,
});
const own = [lane('todo', 'To Do', { role: 'todo', color: '#6b7280' }), lane('plan', 'Plan <b> & "test"'), lane('review', 'Review', { icon: 'eye' })];
const others = [{ boardId: 'bugs', boardName: 'Bugfix', lanes: [lane('bugs-todo', 'To Do')] }, { boardId: 'docs', boardName: 'Docs & "notes"', lanes: own }];
type Rows = [targets: object, refused: Record<string, string>, look: 'menu' | 'compact', role: string | null];

export default {
  'move-to-rows': {
    call: (targets: Rows[0], refused: Rows[1], look: Rows[2], role: Rows[3]) => pieces(drawn(h(MoveToRows, {
      targets, refusal: (id: string) => refused[id] ?? null, look, role: role ?? undefined, rowTestId: 'moves', onPick: () => {},
    }))),
    inputs: (['menu', 'compact'] as const).flatMap((look): Rows[] => [
      [{ own, others: [] }, {}, look, null], [{ own, others }, { plan: 'Its workflow runs.', review: '' }, look, 'menuitem'], [{ own: [], others }, {}, look, null], [{ own: [], others: [] }, {}, look, null],
    ]),
  },
  'image-preview-overlay': {
    call: (url: string, filename: string) => pieces(drawn(h(ImagePreviewOverlay, { url, filename, onClose: () => {} }))),
    inputs: [['data:image/png;base64,AA', 'shot.png'], ['blob:pending-0', 'shot "1" & <2>.png']] as Array<[string, string]>,
  },
};
