import { NamedDialog } from './named';

export const CompletedTasksDialog = ({ onClose }: { onClose: () => void }) => <NamedDialog name="completed tasks" onClose={onClose} />;
