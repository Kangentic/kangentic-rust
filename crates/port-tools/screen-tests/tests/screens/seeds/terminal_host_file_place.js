// A clipboard with an image and no text, and a host that takes each file and keeps it in a folder of its own.
try {
  navigator.clipboard.readText = () => Promise.resolve('');
} catch {
  // A browser that does not let itself be changed has an empty clipboard anyway.
}
window.electronAPI.clipboard.readImage = () => Promise.resolve('/tmp/kangentic-clipboard/pasted-image-host.png');
window.electronAPI.webUtils.getPathForFile = (file) => `/mock/dropped/${file.name}`;
window.__hostCopyCalls = [];
window.__mockHostFiles = (localPath) => {
  window.__hostCopyCalls.push(localPath);
  return { path: `/srv/host-work/.kangentic/uploads/${localPath.split('/').pop()}`, shellName: 'bash' };
};
