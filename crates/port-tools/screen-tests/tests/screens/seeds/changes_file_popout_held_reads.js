// Every read of a file waits until the test lets them go. The mock can hold only one back, and a page may ask twice.
(() => {
  const read = window.electronAPI.git.fileContent;
  let release;
  const released = new Promise((resolve) => { release = resolve; });
  window.__heldFileContentReads = 0;
  window.__fileContentReadsDone = 0;
  window.__releaseFileContentReads = release;
  window.electronAPI.git.fileContent = async (request) => {
    window.__heldFileContentReads += 1;
    await released;
    const content = await read(request);
    window.__fileContentReadsDone += 1;
    return content;
  };
})();
