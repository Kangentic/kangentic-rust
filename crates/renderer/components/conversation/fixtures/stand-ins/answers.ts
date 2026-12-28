// What the hooks of other crates answer in a recording. A scene sets it.
import { create } from 'zustand';

export const NO_PROGRESS = {
  defaultsChosen: false, boardShaped: false, taskCreated: false, draggedToAutoSpawnLane: false, taskDetailOpened: false, complete: false,
};

/** What the layout gave the hooks of other crates at its last drawing. */
export const given: { onPlainFindKey?: () => boolean; sidebar?: { sidebarVisible: boolean; sidebar: { width: number } } } = {};

export const useAnswers = create(() => ({
  searchOpen: false,
  sidebar: { open: true, width: 224, isResizing: false, ready: true },
  progress: NO_PROGRESS,
}));
