import { outside } from '../../../../record/outside';

/** What it is told, for the scene to write down. */
export async function reopenCommandTerminalPanelAfterRestart(projectId: string): Promise<void> { outside.note('reopenCommandTerminalPanelAfterRestart', projectId); }
export function isPanelEnterSkipped(): boolean { return false; }
export function clearPanelEnterSkip(): void {}
