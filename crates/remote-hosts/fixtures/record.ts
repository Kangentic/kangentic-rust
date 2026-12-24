import { files } from './files';
import { hostAccess } from './host-access';
import { hostGit } from './host-git';
import { leaves } from './leaves';
import { routing } from './routing';
import { signIn } from './sign-in';

export default { ...leaves, ...hostAccess, ...routing, ...hostGit, ...files, ...signIn };
