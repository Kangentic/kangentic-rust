// The Board Profiles and the saved prompts of a project.
import { DONE, EXECUTING, PLANNING, type Step, type Values, type World, scenarios, task } from './world';
import type { BoardProfile } from '../../../../../../src/shared/types';

const HEAVY = { id: 'p1', name: 'Heavy', description: 'More', columns: { [EXECUTING]: { modelOverride: 'big', extra: 1 }, gone: { autoSpawn: false } } } as unknown as BoardProfile;
const PROFILES: World = { rows: { a: [task('t1', 1, { profile_id: 'p1' }), task('t2', 2, { profile_id: 'p1' }), task('t3', 3, { profile_id: 'p2' })] }, profiles: [HEAVY, { id: 'p2', name: ' Light É ', columns: {} } as BoardProfile] };
const create = (params: Values, changes?: World): Step => ['create_board_profile', params, changes];
const update = (params: Values, changes?: World): Step => ['update_board_profile', params, changes];
const remove = (params: Values): Step => ['delete_board_profile', params];
const listed: Step = ['list_board_profiles'];

const profileSteps: Step[] = [
  listed, create({}), create({ name: ' ' }), create({ name: null }), create({ name: 5 }), create({ name: 'HEAVY ' }), create({ name: 'p1' }), create({ name: 'light é' }),
  create({ name: ' New ', description: '', columns: { ' executing ': { agentOverride: 'codex', autoSpawn: true, unknown: 1 }, Planning: {}, Merge: { permissionMode: null } } }), listed,
  create({ name: 'Full', description: 'All', columns: { Executing: { planExitTarget: 'x', sessionSpawnStrategy: 'continue', sessionTarget: 'primary', handoffContext: false, permissionMode: 'acceptEdits', effortOverride: 'high', modelOverride: 'm', agentOverride: 'claude', autoSpawn: 0 } } }),
  create({ name: 'a', columns: { Nowhere: {} } }), create({ name: 'a', columns: { Executing: { autoCommand: null } } }), create({ name: 'a', columns: { Executing: { autoCommandMode: 'x' } } }), create({ name: 'a', columns: { Executing: { permissionMode: 'never' } } }),
  create({ name: 'a', columns: { Executing: { sessionTarget: 'x' } } }), create({ name: 'a', columns: { Executing: { sessionSpawnStrategy: 5 } } }), create({ name: 'a', columns: { 2: {}, 1: {} } }), create({ name: 'list', columns: [] }),
  update({}), update({ profile: ' ' }), update({ profile: 'nope' }), update({ profile: 'heavy' }), update({ profile: 'p1', name: ' ' }), update({ profile: 'p1', name: 'light É' }), update({ profile: 'p1', name: ' heavy ' }),
  update({ profile: 'p1', description: '' }), listed, update({ profile: 'p1', description: 'Back' }), update({ profile: 'p1', description: null }), update({ profile: 'p1', columns: { Planning: { modelOverride: 'small' }, Executing: { effortOverride: 'low' } } }), listed,
  update({ profile: 'p1', columns: { Merge: { handoffContext: true } }, replaceColumns: 'yes' }), update({ profile: 'p1', columns: { Merge: { handoffContext: true } }, replaceColumns: true }), update({ profile: 'p1', columns: { Nowhere: {} } }), listed,
  ['sql', `UPDATE swimlanes SET is_archived = 1 WHERE id IN ('${DONE}', '${PLANNING}')`], create({ name: 'b', columns: { Planning: {} } }), listed,
  remove({}), remove({ profile: 'nope' }), remove({ profile: 'HEAVY' }), remove({ profile: 'p2' }), remove({ profile: 'full' }), listed,
  create({ name: 'Idle' }), remove({ profile: 'Idle' }),
  create({ name: 'refused' }, { fileRefusal: 'The file is broken.' }), update({ profile: 'New', name: 'x' }), remove({ profile: 'New' }),
];

/** A phone can send any JSON, and so can a board's file hold any. */
const looseSteps: Step[] = [
  create({ name: 'five', columns: 5 }), create({ name: 'yes', columns: true }), create({ name: 'no', columns: false }), create({ name: 'text', columns: 'x' }), create({ name: 'blank', columns: '' }), create({ name: 'listed', columns: ['Executing'] }), create({ name: 'odd entries', description: 5, columns: { Executing: 5, Planning: [], Merge: 'x' } }), create({ name: 'zero', description: 0 }), create({ name: 'many', description: ['a'] }), listed,
  update({ profile: 'p1', columns: 5 }), update({ profile: 'p1', columns: 'x' }), update({ profile: 'p1', columns: 0 }), update({ profile: 'p1', columns: '', replaceColumns: true }), update({ profile: 'p1', description: 7 }), update({ profile: 'p1', name: 'Heavier' }), listed, update({ profile: 'p1', description: false }), update({ profile: 'p1', columns: [], replaceColumns: true }), listed,
];

const own = (promptId: string, name: string, message = 'Do it.', icon = 'bug') => ({ id: promptId, name, message, icon });
const PROMPTS: World = { prompts: { team: [own('team-1', 'Review É'), own('team-2', 'Ship')], local: [own('mine', 'Mine', 'A\nB')] } };
const prompt = (params: Values, changes?: World): Step => ['create_prompt', params, changes];
const change = (params: Values, changes?: World): Step => ['update_prompt', params, changes];
const drop = (params: Values): Step => ['delete_prompt', params];
const shown: Step = ['list_prompts'];

const promptSteps: Step[] = [
  shown, prompt({ name: ' One ', message: 'a\r\nb\rc' }), prompt({ name: 'One', message: 'again' }), prompt({ name: 'review é', message: 'x' }), prompt({ name: 'Two', message: 'x', icon: 'Rocket', scope: 'personal', position: 1 }), prompt({ name: 'Two', message: 'x', icon: ' rocket ', scope: 'personal', position: 1 }), shown,
  prompt({}), prompt({ name: 'x' }), prompt({ name: 'x', message: 5 }), prompt({ name: 5, message: 'five' }), prompt({ name: null, message: 'x' }), prompt({ name: 'x'.repeat(81), message: 'x' }), prompt({ name: 'x', message: 'y'.repeat(20001) }), prompt({ name: 'x', message: 'bell \u0007' }),
  prompt({ name: 'a', message: 'x', icon: 'trash can' }), prompt({ name: 'a', message: 'x', icon: 'x'.repeat(65) }), prompt({ name: 'a', message: 'x', icon: '' }), prompt({ name: 'b', message: 'x', icon: 5 }), prompt({ name: 'b', message: 'x', icon: null, position: null, scope: null }),
  prompt({ name: 'c', message: 'x', position: 0 }), prompt({ name: 'c', message: 'x', position: 1.5 }), prompt({ name: 'c', message: 'x', position: '2' }), prompt({ name: 'd', message: 'x', position: 'x' }), prompt({ name: 'd', message: 'x', position: 999 }), prompt({ name: 'e', message: 'x', position: '' }), prompt({ name: 'e', message: 'x', position: true }),
  prompt({ name: 'f', message: 'x', scope: 'all' }), prompt({ name: 'f', message: 'x', scope: '' }), prompt({ name: 'g', message: 'x', scope: 5 }), shown,
  change({}), change({ prompt: 'nope', name: 'x' }), change({ prompt: 'ship' }), change({ prompt: 'ship', name: 5 }), change({ prompt: ' SHIP ', name: ' Shipped ' }), change({ prompt: 'team-1', message: 'New\r\n', icon: 'leaf' }), change({ prompt: 'team-1', scope: 'personal' }), change({ prompt: 'mine', scope: 'team', position: 1 }), change({ prompt: 'mine', position: 3 }),
  change({ prompt: 'mine', name: 'One' }), change({ prompt: 'mine', name: '' }), change({ prompt: 'mine', message: '' }), change({ prompt: 'mine', icon: 'nope-icon' }), change({ prompt: 'mine', position: -1 }), change({ prompt: 'mine', scope: 'x' }), shown,
  drop({}), drop({ prompt: 'nope' }), drop({ prompt: 'one' }), drop({ prompt: 'mine' }), shown,
  prompt({ name: 'refused', message: 'x' }, { fileRefusal: 'The file is broken.' }), change({ prompt: 'team-1', name: 'x' }), drop({ prompt: 'team-1' }),
];
const starters: Step[] = [
  shown, change({ prompt: 'review the board', message: 'Mine now.' }), change({ prompt: 'review my board', message: 'Mine now.' }), shown, drop({ prompt: 'starter-review-backlog' }), drop({ prompt: 'starter:review-backlog' }), drop({ prompt: 'nothing here' }), shown,
];

export const board = {
  profiles: scenarios([[PROFILES, profileSteps], [PROFILES, looseSteps], [{}, [listed, update({ profile: 'x' }), create({ name: 'First', columns: { Executing: { modelOverride: 'm' } } }), listed]]]),
  prompts: scenarios([[PROMPTS, promptSteps], [PROMPTS, [[], {}, false, 0].flatMap((icon) => [prompt({ name: 'a', message: 'x', icon }), change({ prompt: 'mine', icon })])], [{ prompts: { team: [{ starter: 'review-board' }, { starter: 'review-backlog' }], local: [] } }, starters], [{ prompts: { team: [], local: [] } }, [shown, drop({ prompt: 'x' }), prompt({ name: 'First', message: 'x' })]],
    // Every starter is removed, so there is none to name.
    [{ prompts: { team: ['review-board', 'right-size-models', 'review-backlog', 'suggest-prompts'].map((starter) => ({ starter, removed: true })), local: [] } } as World, [drop({ prompt: 'x' })]]]),
};
