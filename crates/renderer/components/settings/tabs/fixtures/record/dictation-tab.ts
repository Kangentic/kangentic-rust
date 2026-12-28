// The Dictation tab, and what main says about the models.
import { buildDictationInfo } from '../../../../../../../src/main/transcription/dictation-info';
import { PRESET_MODEL_IDS } from '../../../../../../../src/shared/dictation/dictation-presets';
import type { DictationConfig, DictationHardwareProfile, DictationInfo, DictationModelProgress } from '../../../../../../../src/shared/types';
import type { TabState } from './state';

/** Any machine: it lists every model whatever it has. */
const COMPUTER: DictationHardwareProfile = { cpuModel: 'Test CPU', cpuCores: 8, totalRamGb: 16, hasAvx2: false, gpu: 'none', platform: 'linux', arch: 'x64' };
const WEAK_COMPUTER: DictationHardwareProfile = { ...COMPUTER, cpuCores: 2, totalRamGb: 4 };
export const { nemotronEnglish: NEMOTRON, parakeetV3: PARAKEET, zipformer: ZIPFORMER } = PRESET_MODEL_IDS;
export const PARAKEET_ENGLISH = 'parakeet-tdt-0.6b-en';

/** The answer of main, with the models that `config` runs. */
export const info = (config: DictationConfig, installed: string[] = [], more: Partial<DictationInfo> = {}, computer = COMPUTER): DictationInfo => ({
  ...buildDictationInfo(computer, config, installed), workerUnavailable: false, ...more,
});
export const progress = (modelId: string, more: Partial<DictationModelProgress> = {}): DictationModelProgress => ({ modelId, status: 'downloading', downloadedBytes: 0, totalBytes: 0, ...more });
export const on = (dictation: object = {}, more: TabState = {}): TabState => ({ global: { dictation: { enabled: true, ...dictation } }, ...more });

export const dictationTab: [string, TabState][] = [
  ['dictation', {}],
  ['dictation', { global: { dictation: { enabled: false } } }],
  ['dictation', on()],
  ['dictation', on({ releaseBufferMs: 0, autoSubmit: false })],
  ['dictation', on({ releaseBufferMs: 500, autoSubmit: true })],
  ['dictation', on({}, { global: { dictation: { enabled: true }, hotkeyOverrides: { 'dictation.pushToTalk': 'Mod+Shift+D' } } })],
  ['dictation', on({}, { global: { dictation: { enabled: true }, hotkeyOverrides: { 'dictation.pushToTalk': '' } } })],
];

/** The answers the tests of the port give the tab. */
export const dictationInfo = {
  call: (config: DictationConfig, installed: string[], weak: boolean) => info(config, installed, {}, weak ? WEAK_COMPUTER : COMPUTER),
  inputs: [
    [{ mode: 'custom' }, [], false], [{ mode: 'accurate' }, [], false], [{ mode: 'balanced' }, [], false], [{ mode: 'fast' }, [], false],
    [{ mode: 'custom', engineMode: 'remote', liveModelId: NEMOTRON }, [], false], [{}, [], true],
  ] as [DictationConfig, string[], boolean][],
};
