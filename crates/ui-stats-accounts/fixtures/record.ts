// What the originals answer. tests/recorded/ asks the port the same.
import { i18n } from '@lingui/core';
import { charts } from './record/charts';
import { settings } from './record/settings';

// English, as the source has it.
i18n.loadAndActivate({ locale: 'en', messages: {} });

export default {
  ...charts,
  ...settings,
};
