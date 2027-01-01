() => {
  const element = document.querySelector('[data-testid="artifact-viewer-webview"]');
  const state = {
    queued: [], waiter: null, setLiveCalls: 0, shows: 0, shown: '', shownAll: [], returnedView: null, marksMoved: true,
    resets: 0, widthFits: 0, fits: 0, focuses: 0, glides: [], tools: [], toolKeys: [], picture: [], marks: [], designerCalls: [], edgeCalls: [], themeCalls: [],
  };
  window.__viewerStub = state;
  window.__pushViewerEvent = (event) => {
    if (state.waiter) {
      const { waiter } = state;
      state.waiter = null;
      waiter([event]);
    } else state.queued.push(event);
  };
  element.getWebContentsId = () => 11;
  element.focus = () => { state.focuses += 1; };
  element.executeJavaScript = (code) => {
    if (code.includes('.show(')) {
      state.shows += 1;
      state.shown = code;
      state.shownAll.push(code);
      return Promise.resolve({ ok: true });
    }
    if (code.includes('.setLive(null)')) state.setLiveCalls += 1;
    const designer = /\.setDesignerWorking\((.*)\)$/.exec(code);
    if (designer) state.designerCalls.push(designer[1]);
    const edge = /\.setDesignerEdge\((\w+)\)$/.exec(code);
    if (edge) {
      state.edgeCalls.push(edge[1]);
      state.picture.push(`edge ${edge[1]}`);
      return Promise.resolve(edge[1] === 'true');
    }
    if (code.includes('.setTheme(')) state.themeCalls.push(code);
    if (code.includes('.reset(')) {
      state.resets += 1;
      return Promise.resolve({ x: 0, y: 0, zoom: 1 });
    }
    if (code.includes('.fitView(')) {
      state.fits += 1;
      return Promise.resolve({ x: 0, y: 0, zoom: 0.8, fit: 'view' });
    }
    if (code.includes('.fitWidth(')) {
      state.widthFits += 1;
      return Promise.resolve({ x: 0, y: 0, zoom: 0.9, fit: 'width' });
    }
    if (code.includes('.glideTo(')) state.glides.push(code);
    // The view moves for the picture of a message, and goes back once it is taken.
    if (code.includes('.showMarks()')) {
      state.picture.push('showMarks');
      return Promise.resolve(state.marksMoved);
    }
    if (code.includes('.returnFromMarks()')) {
      state.picture.push('returnFromMarks');
      return Promise.resolve(state.returnedView);
    }
    const tool = /\.setTool\("(\w+)"\)$/.exec(code);
    if (tool) state.tools.push(tool[1]);
    const toolKeys = /\.setToolKeys\((.*)\)$/s.exec(code);
    if (toolKeys) state.toolKeys.push(toolKeys[1]);
    const marks = /\.setMarks\((.*)\)$/s.exec(code);
    if (marks) state.marks = JSON.parse(marks[1]);
    if (code.includes('.markPlaces()')) {
      return Promise.resolve({
        width: element.clientWidth,
        height: element.clientHeight,
        marks: state.marks.map((mark) => ({
          number: mark.number, pending: mark.pending === true, x: 200, y: 100 + mark.number * 60, width: 80, height: 30,
        })),
      });
    }
    if (!code.includes('.next()')) return Promise.resolve(undefined);
    return new Promise((resolve) => {
      if (state.queued.length > 0) resolve(state.queued.splice(0));
      else state.waiter = resolve;
    });
  };
  element.dispatchEvent(new Event('dom-ready'));
}
