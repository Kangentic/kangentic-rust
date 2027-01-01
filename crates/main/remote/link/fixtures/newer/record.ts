// What the desktop app at d1b1d8652 does, which is newer than 0.74.0. Record it with `--original <clone>`.
import { HUB_SCRIPTS_NEWER, runLinkScript } from '../link-script';

export default {
  'hub-script-removed': { call: runLinkScript, inputs: HUB_SCRIPTS_NEWER },
};
