// What the desktop app answers since it changed after 0.74.0. Recorded from a clone of its repo.
import { withoutOwnProcessVariables } from '../../../../../../src/main/shared/child-env';

const HELPERS = ['/opt/Kangentic/chrome-sandbox', '/usr/lib/chromium/chrome-sandbox', '/home/dev/Kangentic/chrome-sandbox', '/opt/Kangentic/chrome-sandbox ', '/opt/kangentic/chrome-sandbox', ''];

export default {
  'without-own-process-variables': {
    call: withoutOwnProcessVariables,
    inputs: [
      [{ PATH: '/bin', CHROME_CRASHPAD_PIPE_NAME: 'x' }], [{ Chrome_Crashpad_Pipe_Name: 'x', OTHER: 'kept' }], [{ SET: 'value', UNSET: undefined }],
      ...HELPERS.map((helper) => [{ CHROME_DEVEL_SANDBOX: helper, OTHER: 'kept' }]), [{ chrome_devel_sandbox: '/opt/Kangentic/chrome-sandbox' }],
    ],
  },
};
