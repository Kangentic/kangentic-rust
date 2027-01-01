/** What a press of the shortcut for dictation does, and how a hold ends. */
import { decidePress } from '../../../../../src/renderer/utils/dictation-hold';
// Each answer of it says how a hold ends, beside what `ui-utils-board` tests, so both crates have the recording.
import { pointerCombosEntry } from '../../../utils/board/fixtures/record/keys';

const flags = [false, true];

export default {
  'decide-press': { call: decidePress, inputs: flags.flatMap((active) => flags.flatMap((finalizing) => flags.map((repeat) => [{ active, finalizing, repeat }]))) as never },
  ...pointerCombosEntry,
};
