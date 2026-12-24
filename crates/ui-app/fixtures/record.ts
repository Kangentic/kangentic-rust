// First, so that the page of the scenes takes the place of the one it makes.
import '../../../scripts/port-record-page';
import projectSwitch from './record/project-switch';
import errors from './record/errors';
import hooks from './record/hooks';
import onboarding from './record/onboarding';
import popover from './record/popover';
import terminal from './record/terminal';
import terminalPane from './record/terminal-pane';

export default { ...errors, ...hooks, ...onboarding, ...popover, ...projectSwitch, ...terminal, ...terminalPane };
