// Of another crate, so it says only what it was given. A click closes it.
import { createElement } from 'react';

interface Given { task: { id: string }; taskProjectId: string | null; onClose: () => void }
export const TaskWorkflowPanel = ({ task, taskProjectId, onClose }: Given) => createElement('other-part', {
  'data-testid': 'TaskWorkflowPanel',
  given: JSON.stringify({ ...(taskProjectId !== null && { projectId: taskProjectId }), task: task.id }),
  onClick: onClose,
});
