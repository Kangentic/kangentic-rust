/** Who keeps the keyboard while an agent uses the page. */
// First: the entry below brings a page of its own.
import { onItsOwnPage } from '../../../../utils/board/fixtures/record/on-its-own-page';
// Its inputs come from a seed that other entries of that file use too, so it is made there.
import { agentInputFocusGuardEntry } from '../../../../utils/board/fixtures/record/focus';
import * as guard from '../../../../../../src/renderer/utils/agent-input-focus-guard';
import { constant, each } from '../../../../utils/board/fixtures/record/helpers';

export const focusGuard = {
  'arm-focus-guard': {
    call: guard.shouldArmFocusGuard,
    inputs: each([0, 1].flatMap((has) => [0, 1].flatMap((body) => [0, 1].flatMap((inside) => [0, 1].map((text) => ({ hasActiveElement: !!has, activeIsBody: !!body, activeInsidePane: !!inside, activeIsTextTarget: !!text })))))),
  },
  'restore-stolen-focus': {
    call: guard.shouldRestoreStolenFocus,
    inputs: each([0, 1].flatMap((connected) => [0, 1].flatMap((target) => [0, 1].flatMap((guest) => [0, 1].map((inside) => ({ restoreTargetConnected: !!connected, activeIsRestoreTarget: !!target, activeIsGuest: !!guest, activeInsidePane: !!inside })))))),
  },
  'agent-input-guard-tail': constant(guard.AGENT_INPUT_GUARD_TAIL_MS),
  ...onItsOwnPage(agentInputFocusGuardEntry),
};
