/** How long a spinner is held back. */
import { SPINNER_STREAK_GAP_MS, SPINNER_WAIT_MS } from '../../../../../src/renderer/utils/spinner-wait';
// Its inputs come from a row of random numbers that other recordings there share.
import { spinnerWaitsEntry } from '../../../utils/text/fixtures/record/screen-state';

export default {
  ...spinnerWaitsEntry,
  'spinner-constants': { call: () => ({ spinnerWaitMs: SPINNER_WAIT_MS, spinnerStreakGapMs: SPINNER_STREAK_GAP_MS }), inputs: [[]] },
};
