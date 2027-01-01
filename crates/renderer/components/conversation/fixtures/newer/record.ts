// The toasts, as the desktop app draws them after 0.74.0. Recorded from a clone of its repo, with `--original <folder>`.
// The page comes first: some originals read it while they load.
import { NOW } from '../record/page';
import { draw, toastCases } from '../record/layout-markup';

const asksForPassword: (typeof toastCases)[number] = ['ToastContainer', {
  toasts: [{ title: 'Ready', message: 'Install it', persistent: true, opens: true, action: { label: 'Restart', icon: 'lock', tip: 'Asks for your password' } }],
}];

export default { toasts: { call: draw, inputs: [...toastCases, asksForPassword], now: NOW } };
