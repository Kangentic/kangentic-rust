import { NamedDialog } from './named';

export const TaskChangesDialog = ({ task, onClose }: { task: { id: string }; onClose: () => void }) => <NamedDialog name={`changes of ${task.id}`} onClose={onClose} />;
