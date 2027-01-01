// What came after 0.74.0. It is recorded from a clone of the desktop repo: scripts/port-record.mjs, `--original`.
// First, as in ../record.ts: some originals read `window` while they load, and React the page.
import '../record/first';
import '../../../../../../hooks/fixtures/record/page';
import artifactsButton from './record/artifacts-button';
import designer from './record/designer';

export default { ...artifactsButton, ...designer };
