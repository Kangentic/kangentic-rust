import { NamedDialog } from './named';

export const NewTaskDialog = ({ swimlaneId, onClose }: { swimlaneId: string; onClose: () => void }) => <NamedDialog name={`new task in ${swimlaneId}`} onClose={onClose} />;
