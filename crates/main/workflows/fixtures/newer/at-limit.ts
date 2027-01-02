// What becomes of a task whose agent waits at its account's usage limit, and of one that is resumed after a day.
import { setLimitWaitLookup } from '../../../../../src/main/accounts/limit-wait';
import { check, hanging, methods as hangMethods } from '../record/hang';
import { entry, methods as recoveryMethods, minutes, reply, stopped, turn, world } from '../record/recovery';
import { liveSession, scenarios, type App, type Call, type Methods, type World } from '../record/app';
import { NOT_DONE, NO_BLOCKERS } from '../record/step';

const DAYS = minutes(30 * 60);
/** From here on the sessions of `waitsAtLimit` wait. */
const limits = (app: App) => { setLimitWaitLookup((sessionId) => app.turns.waitsAtLimit?.includes(sessionId) ?? false); };
const LIMITS: Call = ['limits'];
const waiting = (...sessions: string[]): Call => ['set', { waitsAtLimit: sessions }];
const sql = (statement: string): Call => ['sql', 'a', statement];

const answers = { judge: [NOT_DONE, NO_BLOCKERS], replies: reply() };
const both: World = { sessions: [liveSession('s', 't', { agentSessionId: 'talk' }), liveSession('s2', 't', { agentSessionId: 'talk' })], activity: { s: 'idle', s2: 'idle' } };
const inNext = sql("UPDATE tasks SET session_id = 's2'");
const serials = { s: 3, s2: 3 };
const ofNext = { judge: [NOT_DONE, NO_BLOCKERS], replies: { s2: reply().s } };

const RECOVERIES: Array<[World, Call[]]> = [
  // Nothing is asked or typed for more than a day, and then it goes on.
  [world({ ...answers, waitsAtLimit: ['s'] }), [LIMITS, ['idle', 's'], minutes(5), entry, minutes(1), DAYS, entry, waiting(), minutes(1), entry]],
  // The turn that met the limit had been asked for, and the task starts again on another account.
  [world({ workSerials: serials, ...ofNext }, both), [
    LIMITS, stopped, minutes(5), ['turnFailed', 's'], waiting('s'), minutes(15), DAYS, entry, sql('UPDATE tasks SET session_id = NULL'), minutes(2), entry, waiting(), inNext, ['idle', 's2'], entry, minutes(1), entry, minutes(15), entry,
  ]],
  // An attempt is the first to see the new session, which waits.
  [world({ workSerials: serials, ...ofNext }, both), [LIMITS, stopped, inNext, waiting('s2'), minutes(5), entry, waiting(), minutes(1), entry]],
  [world({ workSerials: serials }, { ...both, activity: { s: 'idle', s2: 'permission' } }), [LIMITS, stopped, inNext, waiting('s2'), minutes(5), entry]],
  [world({ workSerials: serials }, { ...both, activity: { s: 'idle', s2: 'thinking' } }), [LIMITS, stopped, inNext, waiting('s2'), minutes(5), entry]],
  // No word of a stall either, when every nudge was used.
  [world({ workSerials: serials }, both), [LIMITS, stopped, minutes(5), ...turn(4), minutes(15), ...turn(5), minutes(30), ...turn(6), minutes(60), inNext, waiting('s2'), minutes(60), entry]],
  // A verdict, a new timer and a resume end the count of the wait.
  [world({ waitsAtLimit: ['s'] }), [LIMITS, stopped, minutes(5), entry, stopped, entry]],
  [world({ waitsAtLimit: ['s'] }), [LIMITS, stopped, minutes(5), ['resume', 'user'], entry]],
  [world({ waitsAtLimit: ['s'] }), [LIMITS, stopped, minutes(5), ['resume'], entry]],
  // A resume at the limit.
  [world({ ...answers, waitsAtLimit: ['s'] }), [LIMITS, ['resume', 'recovery'], ['tick', 1], entry, minutes(60), waiting(), minutes(1), entry]],
];

const nudgedOnce: Call[] = [stopped, minutes(5), ...turn(4), ['forget', 't'], DAYS];
const RESUMES: Array<[World, Call[]]> = [
  [world(), [stopped, minutes(4), ['resume', 'user'], entry]],
  // The nudges of before count, and the time does not.
  [world(answers), [...nudgedOnce, ['resume', 'user'], entry, minutes(15), entry]],
  [world(), [...nudgedOnce, ['verdict', { verdict: 'stopped', workSerial: 4 }, { resumedBy: 'user' }], entry, minutes(15), entry]],
  ...[{ verdict: 'working' }, { verdict: 'move-held', heldMoveTo: 'Testing' }, { verdict: 'check-failed' }].map((result): [World, Call[]] => (
    [world(), [...nudgedOnce, ['verdict', { workSerial: 4, ...result }, { resumedBy: 'user' }], entry]])),
  // A turn that ends by itself is no resume.
  [world(), [...nudgedOnce, ['verdict', { verdict: 'stopped', workSerial: 4 }], entry]],
  [world(), [...nudgedOnce, ['resume'], entry]],
];

const HANGS: Array<[World, Call[]]> = [
  [hanging({ waitsAtLimit: ['s'] }), [LIMITS, check, minutes(5), check, waiting(), check]],
  [hanging({ waitsAtLimit: ['other'] }), [LIMITS, check]],
  // It was interrupted before the wait, and hangs again after it.
  [hanging(), [LIMITS, check, waiting('s'), minutes(5), check, waiting(), check]],
];

const withLimits = (methods: Methods): Methods => ({ ...methods, limits });
export default {
  'recovery-at-limit': scenarios(withLimits(recoveryMethods), RECOVERIES),
  'recovery-resumed': scenarios(withLimits(recoveryMethods), RESUMES),
  'hangs-at-limit': scenarios(withLimits(hangMethods), HANGS),
};
