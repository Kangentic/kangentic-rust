import { outside } from '../../../../record/outside';

/** What it is told, for the scene to write down. */
export function receiveDesignGuideChanged(changed: unknown): void { outside.note('receiveDesignGuideChanged', changed); }
