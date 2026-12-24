import { i18n } from '@lingui/core';
import { automations } from './record/automations';
import { artifacts } from './record/artifacts';
import { artifactLinks } from './record/artifact-links';
import { board } from './record/board';
import { designGuide } from './record/design-guide';
import { errorReporting } from './record/error-reporting';
import { keybindings } from './record/keybindings';
import { retrieval } from './record/retrieval';
import { taskArtifacts } from './record/task-artifacts';

// English, as the source has it.
i18n.loadAndActivate({ locale: 'en', messages: {} });

export default {
  ...artifactLinks,
  ...artifacts,
  ...automations,
  ...board,
  ...designGuide,
  ...errorReporting,
  ...keybindings,
  ...retrieval,
  ...taskArtifacts,
};
