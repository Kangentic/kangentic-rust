// The first drawing of dictation's chip in every state it has words for. `tests/recorded/dictation.rs` puts the same
// state in its store. The chip stands in its corner here, because nothing on a page that is not there has a place.
import { drawn } from '../../../../../../../../scripts/port-record-page';
import { pieces } from '../../../../forms/fixtures/record/pieces';
import { WindowDictation } from '../../../../../../../../src/renderer/components/dictation/WindowDictation';
import { useDictationStore } from '../../../../../../../../src/renderer/stores/dictation-store';

const usual = useDictationStore.getState();
const progress = (status: string, downloadedBytes: number, totalBytes: number) => ({ modelProgress: { modelId: 'a-model', status, downloadedBytes, totalBytes } });
const terminal = { targetKind: 'terminal', targetSessionId: 'a' };
const field = { targetKind: 'input' };

export default {
  'dictation-chip': {
    call: (state: Record<string, unknown>) => {
      useDictationStore.setState({ ...usual, ...state } as typeof usual, true);
      try { return pieces(drawn(<WindowDictation />)); } finally { useDictationStore.setState(usual, true); }
    },
    inputs: [
      {}, { concealed: true }, { status: 'recording', concealed: true, ...terminal },
      { status: 'recording', willSubmit: true, ...terminal }, { status: 'recording', ...terminal }, { status: 'recording', willSubmit: true, ...field },
      { status: 'recording' }, { status: 'recording', willSubmit: true }, { status: 'recording', refusal: 'password' },
      { status: 'finalizing', willSubmit: true, ...terminal }, { status: 'finalizing', ...field }, { status: 'finalizing', willSubmit: true }, { status: 'finalizing', refusal: 'password' },
      { status: 'error', error: 'No microphone' }, { status: 'error', error: '' }, { status: 'error', error: null, willSubmit: true }, { status: 'recording', error: 'Said anyway', ...terminal },
      { status: 'busy', busyReason: 'terminal-paste', ...terminal }, { status: 'busy', busyReason: 'other-window' }, { status: 'busy', busyReason: null },
      { status: 'busy', busyReason: 'terminal-paste', ...progress('downloading', 1, 2) },
      progress('downloading', 35, 70), progress('downloading', 0, 0), progress('downloading', 1, 3), progress('downloading', 1, 200), progress('downloading', 80, 70), progress('downloading', 5, -1),
      progress('verifying', 70, 70), progress('done', 70, 70), progress('error', 0, 0), { concealed: true, ...progress('downloading', 1, 2) },
      { status: 'recording', willSubmit: true, ...terminal, ...progress('downloading', 1, 2) }, { status: 'recording', ...progress('downloading', 1, 2) },
      { status: 'recording', ...terminal, ...progress('verifying', 2, 2) }, { status: 'error', error: 'Broken', ...progress('downloading', 1, 2) },
    ].map((state) => [state]) as [Record<string, unknown>][],
  },
};
