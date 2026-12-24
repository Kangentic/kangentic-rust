import { outside } from '../../../../record/outside';

/** What it is told, for the scene to write down. */
export function handleArtifactsChanged(changed: unknown): void { outside.note('handleArtifactsChanged', changed); }
export function openArtifactsForAgent(): void {}
