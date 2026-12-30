window.__mockPreConfigure((state) => {
  state.projectConfigs['/mock/sample-app'] = { browser: { enabled: true } };
});
// More shortcuts than have room beside the four buttons that every task has.
window.electronAPI.boardConfig.getShortcuts = async () => ['One', 'Two', 'Three', 'Four', 'Five', 'Six'].map((name, index) => ({
  id: `shortcut-${index}`, label: `Shortcut ${name}`, icon: 'zap', command: `echo ${index}`,
}));
