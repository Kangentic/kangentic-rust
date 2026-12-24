import { i18n } from '@lingui/core';
import { artifacts } from './record/artifacts';
import { artifactLinks } from './record/artifact-links';
import { designGuide } from './record/design-guide';
import { taskArtifacts } from './record/task-artifacts';

// English, as the source has it.
i18n.loadAndActivate({ locale: 'en', messages: {} });

export default {
  ...artifactLinks,
  ...artifacts,
  ...designGuide,
  ...taskArtifacts,
};
