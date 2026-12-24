import { part } from '../../../part';

export const HostDegradedStrip = ({ project }: { project: { id: string } }) => part('HostDegradedStrip', { project: project.id });
