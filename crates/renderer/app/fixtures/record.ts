// First, so that the page of the scenes takes the place of the one it makes.
import '../../../../scripts/port-record-page';
import app from './record/app';
import projectSwitch from './record/project-switch';
import errors from './record/errors';
import hooks from './record/hooks';
import onboarding from './record/onboarding';
import popover from './record/popover';
import start from './record/start';
import startNotices from './record/start-notices';
import terminal from './record/terminal';
import terminalPane from './record/terminal-pane';
// After `app`, which has to set what the stores read while they load.
import agentPushes from './record/agent-pushes';
import autoNames from './record/auto-names';
import notices from './record/notices';
import idleToast from './record/idle-toast';
import spinnerWait from './record/spinner-wait';
import terminalLinkHandler from './record/terminal-link-handler';
import terminalOutput from './record/terminal-output';
// Last, because it loads a page of its own.
import focusAndSounds from './record/focus-and-sounds';

export default { ...app, ...errors, ...hooks, ...onboarding, ...popover, ...projectSwitch, ...start, ...terminal, ...terminalPane, ...agentPushes, ...autoNames, ...notices, ...idleToast, ...spinnerWait, ...terminalLinkHandler, ...terminalOutput, ...startNotices, ...focusAndSounds };
