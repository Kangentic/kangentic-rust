// The steps of the welcome screen and the places of their hints. tests/first_steps.rs asks the port the same.
import { placeCallout, placeUnanchoredCallout } from '../../../../../../src/renderer/components/onboarding/WalkthroughLayer';
import { WALKTHROUGH_STEPS, resolveNextStep, resolveStepLabel } from '../../../../../../src/renderer/components/onboarding/walkthrough-steps';
import { resolveText } from '../../../../../../src/shared/i18n/text';
import { i18n } from '@lingui/core';
import type { OnboardingStepKey, Swimlane } from '../../../../../../src/shared/types';
import { executing, lane, planning, toDo } from './samples';

interface Box { left: number; top: number; width: number; height: number }
type View = [width: number, height: number];

const box = (left: number, top: number, width: number, height: number): Box => ({ left, top, width, height });
/** The originals ask the window how large it is. */
const seenIn = ([innerWidth, innerHeight]: View) => Object.assign(window, { innerWidth, innerHeight });

const boards: Swimlane[][] = [
  [toDo, planning, executing],
  [executing, planning, toDo],
  [toDo, { ...planning, name: 'Design first', permission_mode: null }, executing],
  [toDo, { ...planning, is_ghost: true }, { ...executing, is_archived: true }],
  [{ ...toDo, is_ghost: true }, executing],
  [lane('b', 5), lane('a', 5), lane('gone', 0, { is_archived: true })],
  [lane('second', 3, { auto_spawn: true }), lane('first', 3, { auto_spawn: true })],
  [],
];

const keys = WALKTHROUGH_STEPS.map((step) => step.key);
const views: View[] = [[1000, 800], [964, 600], [300, 150]];
const cutouts = [box(400, 300, 100, 40), box(10, 5, 160, 700), box(830, 5, 160, 700), box(0, 0, 964, 600), box(350, 20, 300, 40), box(-50, -80, 20, 20), box(340, 200, 284, 500), box(980, 780, 60, 60)];
const dialogs = [[], [box(300, 100, 400, 500)], [box(100, 100, 200, 300), box(700, 40, 250, 500)], [box(0, 0, 1000, 800)], [box(340, 10, 320, 250)]];

export const firstSteps = {
  'first-steps': {
    call: (swimlanes: Swimlane[]) => WALKTHROUGH_STEPS.map((step) => {
      let opens: unknown = null;
      step.activate({
        openProjectSettings: (tab) => { opens = ['settings', tab]; },
        openBoardManager: (id) => { opens = ['board manager', id]; },
        requestNewTask: () => { opens = ['new task']; },
        swimlanes,
      });
      return [
        step.key, step.opensDialog, opens, step.resolveTargetSelector(swimlanes), resolveStepLabel(step, swimlanes), resolveText(i18n, step.description as never),
        step.calloutTitle(swimlanes), step.calloutBody(swimlanes),
      ];
    }),
    inputs: boards.map((swimlanes): [Swimlane[]] => [swimlanes]),
  },
  /** The first argument says which steps are done, one digit each. */
  'next-step': {
    call: (done: string, after: OnboardingStepKey | null) => {
      const progress = Object.fromEntries(keys.map((key, index) => [key, done[index] === '1'])) as Record<OnboardingStepKey, boolean>;
      return resolveNextStep(progress, after)?.key ?? null;
    },
    inputs: Array.from({ length: 32 }, (_, bits) => bits.toString(2).padStart(5, '0')).flatMap((done) => [null, ...keys].map((after): [string, OnboardingStepKey | null] => [done, after])),
  },
  'hint-beside': {
    call: (cutout: Box, open: Box[], view: View) => { seenIn(view); return placeCallout(cutout, open); },
    inputs: views.flatMap((view) => dialogs.flatMap((open) => cutouts.map((cutout): [Box, Box[], View] => [cutout, open, view]))),
  },
  'hint-alone': {
    call: (open: Box[], view: View) => { seenIn(view); return placeUnanchoredCallout(open); },
    inputs: views.flatMap((view) => [...dialogs, [box(500, 20, 480, 700)], [box(10, 700, 200, 90)]].map((open): [Box[], View] => [open, view])),
  },
};
