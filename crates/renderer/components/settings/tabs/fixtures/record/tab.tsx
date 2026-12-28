// One tab as the settings panel draws it.
import { SettingsContent } from '../../../../../../../src/renderer/components/settings/AppSettingsPanel';
import * as promptHook from '../../../../../../../src/renderer/hooks/useProjectBoardPrompts';
import { fill, startOver, type TabState } from './state';

export const filledTab = (tab: string, state: TabState) => {
  startOver();
  fill(state);
  (promptHook as unknown as { showPromptFiles: (files: unknown) => void }).showPromptFiles(state.promptsRead ? state.prompts : null);
  const { shells, fonts } = state as { shells?: never[]; fonts?: string[] };
  return <SettingsContent activeTab={tab} isSearching={false} searchQuery="" matchingTabs={[]} navigateToTab={() => {}} shells={shells ?? []} fonts={fonts ?? []} />;
};
