// The names of a phone's permissions, in English.
import {
  MOBILE_ACCESS_LEVEL_OPTIONS, MOBILE_PERMISSION_GROUP_LABELS, MOBILE_PERMISSION_LABELS,
} from '../../../../../../../src/renderer/components/settings/tabs/mobile-permission-labels';
import { translateText } from '../../../../../../../src/renderer/i18n/translate';

const said = (labels: Record<string, Record<string, Parameters<typeof translateText>[0]>>) => Object.entries(labels)
  .map(([key, texts]) => [key, ...Object.values(texts).map((text) => translateText(text))]);

export const permissionLabels = {
  call: () => ({
    verbs: said(MOBILE_PERMISSION_LABELS as never).sort(([one], [other]) => (one < other ? -1 : 1)),
    groups: said(MOBILE_PERMISSION_GROUP_LABELS as never),
    levels: MOBILE_ACCESS_LEVEL_OPTIONS.map(({ level, label, tip }) => [level, translateText(label), translateText(tip)]),
  }),
  inputs: [[]] as [][],
};
