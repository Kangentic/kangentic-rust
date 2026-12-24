// First: some originals read `window` while they load.
import '../../ui-hooks/fixtures/record/page';
import hooks from './record/hooks';
import onboarding from './record/onboarding';

export default { ...hooks, ...onboarding };
