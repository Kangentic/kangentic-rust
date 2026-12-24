import { outside } from '../../../record/outside';

/** What it is told, for the scene to write down. */
export function receivePopOutOpenSet(openInstanceKeys: string[]): void { outside.note('receivePopOutOpenSet', openInstanceKeys); }
