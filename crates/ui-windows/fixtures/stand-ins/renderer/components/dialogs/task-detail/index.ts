// The parts of the task window that draw something are of another crate, so they draw only their name here.
import { createElement } from 'react';

const named = (name: string) => () => createElement('p', null, name);

export const TaskDetailHeader = named('TaskDetailHeader');
export const TaskDetailEditForm = named('TaskDetailEditForm');
export const TaskDetailBody = named('TaskDetailBody');
export const ImagePreviewOverlay = named('ImagePreviewOverlay');
export { useAttachments } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useAttachments';
export { useBranchConfig } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useBranchConfig';
export { useCopyDisplayId } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useCopyDisplayId';
export { useTaskSessionState } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useTaskSessionState';
export { useTaskActions } from '../../../../../../../../src/renderer/components/dialogs/task-detail/useTaskActions';
export { taskHasDescriptionContent } from '../../../../../../../../src/renderer/components/dialogs/task-detail/description-content';
export { BoardTaskDetailHost } from '../../../../../../../../src/renderer/components/dialogs/task-detail/BoardTaskDetailHost';
export { TaskDetailHostProvider, useTaskDetailHost } from '../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
export { adjacentSwimlane } from '../../../../../../../../src/renderer/components/dialogs/task-detail/adjacent-swimlane';
