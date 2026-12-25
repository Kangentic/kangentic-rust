// Of another crate, so it says only what it was given. A click puts it away, and the end of its slide is heard.
import { createElement } from 'react';

interface Given { task: { id: string }; projectId: string; showing: boolean; ownsKeys: boolean; onShowAgent: () => void; motion: string | null; onMotionEnd: () => void }
export const ArtifactsView = ({ task, projectId, showing, ownsKeys, onShowAgent, motion, onMotionEnd }: Given) => createElement('other-part', {
  'data-testid': 'ArtifactsView',
  given: JSON.stringify({ ...(motion && { motion }), ownsKeys, projectId, showing, task: task.id }),
  onClick: onShowAgent,
  onAnimationEnd: onMotionEnd,
});
