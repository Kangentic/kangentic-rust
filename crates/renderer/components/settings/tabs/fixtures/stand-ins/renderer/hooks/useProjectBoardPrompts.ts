// The prompts of the state that is drawn, read already. The original reads them after the first drawing.
import type { BoardPromptFiles } from '../../../../../../../../../src/shared/board/board-prompts';

let files: BoardPromptFiles | null = null;
export const showPromptFiles = (next: BoardPromptFiles | null) => { files = next; };
export const useProjectBoardPromptFiles = () => files;
export const useProjectBoardPrompts = () => [];
