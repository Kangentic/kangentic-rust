import { hostAccess } from './host-access';
import { leaves } from './leaves';
import { routing } from './routing';

export default { ...leaves, ...hostAccess, ...routing };
