import { outside } from '../../../../record/outside';

/** What it is told, for the scene to write down. */
export function toastPublishEnded(ended: unknown): void { outside.note('toastPublishEnded', ended); }
export function showPublishButton(): () => void { return () => undefined; }
