import { files } from './files';
import { hostAccess } from './host-access';
import { hostGit } from './host-git';
import { leaves } from './leaves';
import { relay } from './relay';
import { routing } from './routing';
import { signIn } from './sign-in';

export default { ...leaves, ...hostAccess, ...routing, ...hostGit, ...files, ...signIn, ...relay };
