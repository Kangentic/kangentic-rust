// The toasts, as the desktop app draws them after 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
// The page comes first: some originals read it while they load.
import { NOW } from '../record/page';
import { draw, toastCases } from '../record/layout-markup';

export default { toasts: { call: draw, inputs: toastCases, now: NOW } };
