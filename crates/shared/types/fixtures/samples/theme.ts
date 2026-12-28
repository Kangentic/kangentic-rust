import type { TerminalColorOverrides, ThemeChoice, ThemeMode } from '../../../../../src/shared/types';

export const samples = {
  ThemeChoice: [
    { theme: 'peach', themeFollowsSystem: true, themeLight: 'peach', themeDark: 'peach' },
    { theme: 'dark', themeFollowsSystem: false, themeLight: 'dark', themeDark: 'dark' },
  ] satisfies ThemeChoice[],
  TerminalColorOverrides: [
    { background: 'text 2', foreground: 'text 3', cursor: 'text 4' },
    {  },
  ] satisfies TerminalColorOverrides[],
};

export const values = {
  ThemeMode: Object.keys({ dark: true, light: true, rust: true, clay: true, moon: true, forest: true, ocean: true, ember: true, sand: true, mint: true, sky: true, peach: true } satisfies Record<ThemeMode, true>),
};
