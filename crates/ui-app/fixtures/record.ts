// First, so that the page of the scenes takes the place of the one it makes.
import '../../../scripts/port-record-page';
import hooks from './record/hooks';
import onboarding from './record/onboarding';
import popover from './record/popover';

export default { ...hooks, ...onboarding, ...popover };
