// In place of the hook that takes dropped files, which another crate has. A walk says whether files are dragged.
import { useEffect } from 'react';
import type { PastedImageCapability } from '../../../../../../../../../src/shared/types';
import { play } from './useTerminal';

const nothing = () => {};

export function useTerminalFileDrop(sessionId: string | null, _focus: () => void, _paste: (text: string) => boolean, shellName?: string, images?: PastedImageCapability) {
  const template = images?.pastedImageReferenceTemplate ?? null;
  useEffect(() => play()?.hear('takes files', sessionId, shellName ?? null, template), [sessionId, shellName, template]);
  return {
    fileDragActive: play()?.fileDrag ?? false,
    hoveringOverlay: false,
    handleOverlayDragEnter: nothing,
    handleOverlayDragLeave: nothing,
    handleOverlayDragOver: nothing,
    handleOverlayDrop: nothing,
  };
}
