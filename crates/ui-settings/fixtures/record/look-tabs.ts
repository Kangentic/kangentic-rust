// The Theme, Terminal and Hotkeys tabs.
import { OPEN, PROJECTS, type TabState } from './state';

const SHELLS = [{ name: 'PowerShell 7', path: 'C:\\Program Files\\PowerShell\\7\\pwsh.exe' }, { name: 'WSL: Ubuntu', path: 'wsl -d Ubuntu' }];
export const FONTS = ['Cascadia Mono', 'Consolas', 'Fira Code'];
const terminal = (own: Record<string, unknown>, more: TabState = {}): TabState => ({ shells: SHELLS, fonts: FONTS, global: { terminal: own }, ...more });
const hotkeys = (own: Record<string, string>): TabState => ({ global: { hotkeyOverrides: own } });
const pair = { themeFollowsSystem: true, themeDark: 'forest', themeLight: 'sand' };

export const lookTabs: [string, TabState][] = [
  ['theme', {}],
  ['theme', OPEN],
  ['theme', { ...OPEN, global: { theme: 'clay' }, overrides: { theme: 'moon' } }],
  ['theme', { ...OPEN, overrides: { theme: 'peach' }, settingsPath: PROJECTS[1].path }],
  ['theme', { global: { theme: 'someone-elses' } }],
  ['theme', { global: pair }],
  ['theme', { global: pair, systemPrefersDark: true }],
  ['theme', { global: { ...pair, themeDark: 'clay', themeLight: 'someone-elses' } }],
  ['terminal', {}],
  ['terminal', terminal({})],
  ['terminal', terminal({ shell: 'wsl -d Ubuntu', fontSize: 18, fontFamily: 'Fira Code', cursorStyle: 'underline' })],
  ['terminal', terminal({ shell: null, fontSize: 13.5, fontFamily: '', cursorStyle: 'bar' })],
  ['terminal', terminal({ shell: 'a shell that is gone', fontSize: 40, colors: { background: '#ff0000', foreground: '', cursor: '#00ff00' } })],
  ['terminal', terminal({ fontSize: 5 }, { ...OPEN, overrides: { theme: 'clay', terminal: { fontSize: 20 } } })],
  ['hotkeys', {}],
  ['hotkeys', hotkeys({ 'view.toggleSidebar': 'Mod+Shift+G' })],
  ['hotkeys', hotkeys({ 'view.toggleSidebar': 'Mod+Shift+P' })],
  ['hotkeys', hotkeys({ 'view.toggleSidebar': 'Mod+Tab', 'commandBar.toggle': 'Mod+Shift+F' })],
  ['hotkeys', hotkeys({ 'view.toggleSidebar': 'Mod+C', 'session.cyclePrev': 'Ctrl+Shift+Y' })],
  ['hotkeys', hotkeys({ 'terminal.openLinkInApp': 'Mod+Click' })],
  ['hotkeys', hotkeys({ 'view.toggleSidebar': '', 'dialog.dismiss': 'F4' })],
];
