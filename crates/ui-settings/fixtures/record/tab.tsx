// One tab as the settings panel draws it.
import { SettingsContent } from '../../../../src/renderer/components/settings/AppSettingsPanel';
import { fill, startOver, type TabState } from './state';

export const filledTab = (tab: string, state: TabState) => {
  startOver();
  fill(state);
  const { shells, fonts } = state as { shells?: never[]; fonts?: string[] };
  return <SettingsContent activeTab={tab} isSearching={false} searchQuery="" matchingTabs={[]} navigateToTab={() => {}} shells={shells ?? []} fonts={fonts ?? []} />;
};
