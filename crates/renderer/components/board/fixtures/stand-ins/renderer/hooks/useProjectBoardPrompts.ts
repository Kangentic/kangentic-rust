// The original reads a project's prompts from the main process after its first drawing. Here they are the scenario's.
import type { BoardPrompt } from '../../../../../../../../src/shared/board/board-prompts';

export function useProjectBoardPrompts(projectPath: string | null | undefined, active = true): BoardPrompt[] {
  const { boardPrompts } = globalThis as { boardPrompts?: BoardPrompt[] };
  return projectPath && active ? boardPrompts ?? [] : [];
}
export const useProjectBoardPromptFiles = () => null;
