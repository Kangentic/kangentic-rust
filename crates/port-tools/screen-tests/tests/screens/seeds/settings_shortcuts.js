// The mock keeps no shortcuts. This keeps them as the core does, in two files: those of the team first, and an id for each on writing.
(function () {
  var store = {
    files: { team: [], local: [] },
    // How many times the page wrote, and how many answers to its reading have arrived.
    writes: 0,
    reads: 0,
    // What the core says when it cannot write the personal file.
    refusal: null,
    release: function () {},
  };
  var gate = null;
  var nextId = 1;
  window.__shortcuts = store;

  store.seed = function (files) {
    store.files = files;
    gate = null;
    nextId = 1;
    return window.__zustandStores.board.getState().loadShortcuts();
  };
  // Holds the answers back until `release`.
  store.hold = function () {
    store.reads = 0;
    gate = new Promise(function (resolve) { store.release = resolve; });
  };

  var board = window.electronAPI.boardConfig;
  board.getShortcuts = async function () {
    var from = function (source) {
      return store.files[source].map(function (shortcut) { return Object.assign({}, shortcut, { source: source }); });
    };
    var answer = from('team').concat(from('local'));
    await gate;
    store.reads += 1;
    return answer;
  };
  board.setShortcuts = async function (shortcuts, target) {
    store.writes += 1;
    if (target === 'local' && store.refusal) throw new Error(store.refusal);
    store.files[target] = shortcuts.map(function (shortcut) {
      return Object.assign({}, shortcut, { id: shortcut.id ?? 'written-' + nextId++ });
    });
  };
})();
