import { NamedDialog } from './named';

export const BoardManagerDialog = ({ initialColumnId, onClose }: { initialColumnId: string | null; onClose: () => void }) => <NamedDialog name={`board manager at ${initialColumnId ?? 'nothing'}`} onClose={onClose} />;
