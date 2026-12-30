// What the graphics did in the last run, and what the settings say of them.
(({ recovered, software, enabled, offBy, savedLate, project, restartFails }) => {
  window.__mockGpuNoticePending = recovered;
  window.__mockGpuSoftwareRendering = software;
  window.__mockGraphicsRestartRejects = restartFails;
  if (savedLate) {
    // The core turns the graphics off only while the page starts. Whoever asked for the settings before the notice came hears "on".
    let isSaved = false;
    const { config, gpuHealth } = window.electronAPI;
    const readStatus = gpuHealth.readStatus;
    gpuHealth.readStatus = async () => {
      const status = await readStatus.call(gpuHealth);
      // After two frames each read of the start has been asked.
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      isSaved = true;
      return status;
    };
    for (const name of ['get', 'getGlobal']) {
      const read = config[name];
      config[name] = async (...input) => {
        // As it is when the read is asked, not when its answer comes.
        const graphicsAccelerationEnabled = !isSaved;
        return { ...(await read.apply(config, input)), graphicsAccelerationEnabled };
      };
    }
  }
  window.__mockPreConfigure((state) => {
    const now = new Date().toISOString();
    state.projects.push({
      id: 'project-one', name: 'Sample app', path: '/mock/sample-app', github_url: null, default_agent: 'claude',
      last_opened: now, created_at: now,
    });
    state.DEFAULT_SWIMLANES.forEach((template, position) => {
      state.swimlanes.push({ ...template, id: 'lane-' + position, position, created_at: now });
    });
    state.config.graphicsAccelerationEnabled = enabled;
    state.config.graphicsAccelerationOffBy = offBy;
    // Without this the app saves it at the start, and reads the settings once more.
    state.config.onboardedProjectIds = [];
    return project ? { currentProjectId: 'project-one' } : {};
  });
})(${HOW});
