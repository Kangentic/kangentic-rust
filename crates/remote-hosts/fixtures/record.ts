import { takeAwayDisk } from './empty-disk';
import { files } from './files';
import { hostAccess } from './host-access';
import { hostAdmin } from './host-admin';
import { hostGit } from './host-git';
import { hosting } from './hosting';
import { leaves } from './leaves';
import { programUpdate } from './program-update';
import { rejoin } from './rejoin';
import { relay } from './relay';
import { routing } from './routing';
import { signIn } from './sign-in';

takeAwayDisk();

export default { ...leaves, ...hostAccess, ...routing, ...hostGit, ...files, ...signIn, ...relay, ...programUpdate, ...rejoin, ...hostAdmin, ...hosting };