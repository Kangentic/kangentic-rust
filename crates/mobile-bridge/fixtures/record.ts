// Records what the original does for a paired phone.
import base from './record/base';
import feeds from './record/feeds';
import session from './record/session';

export default { ...base, ...feeds, ...session };
