/**
 * `window.__monaco` for the specs that read the diff editor through it. The port has an editor of its own, so this
 * says in monaco's words what that editor answers. `crates/port-tools/spec-page/src/on_window/editor.rs` puts the answers on
 * `window.__portDiffViewers`.
 *
 * Nothing here works out what the editor should show. Focus, sizes and elements come from the page. Where it is
 * scrolled to and which lines are seen come from the editor's state, as in monaco: a frame is drawn later, so right
 * after the texts were replaced the page still shows the old lines, and a spec would pass on those.
 *
 * It has what the specs call and nothing else. Any other name throws an error that starts with `rig:`.
 * JavaScript, because the specs call it in the page. The page loads it as text, so `installEditor` uses nothing from
 * outside itself.
 */

/** The text of the script a page runs before its own. */
export function editorScript() {
  return `(${installEditor.toString()})();`;
}

/* global window, document, queueMicrotask */
function installEditor() {
  // The number is the stand-in's own. A spec only hands it back to `getOption`.
  const WRAPPING_INFO = 1;
  /** Each viewer's object by its id. A spec tells by it whether the viewer is still the same one. */
  const known = new Map();
  let isListening = false;

  /** The members, with an error for any other name in place of `undefined`. */
  function named(what, members) {
    return new Proxy(members, {
      get(target, name) {
        // What a promise and `JSON.stringify` look for in any object.
        if (name in target || typeof name === 'symbol' || name === 'then' || name === 'toJSON') return target[name];
        throw new Error(`rig: the stand-in for monaco has no ${name} on ${what}`);
      },
    });
  }

  function listen(listeners, listener) {
    listeners.add(listener);
    return { dispose: () => listeners.delete(listener) };
  }

  function tell(listeners) {
    for (const listener of [...listeners]) {
      try {
        listener();
      } catch (error) {
        // The others still have to hear of it.
        queueMicrotask(() => { throw error; });
      }
    }
  }

  function makeModel(viewers, id, isModified) {
    const lines = () => viewers.text(id, isModified).split(/\r\n|\r|\n/);
    const maxColumn = (lineNumber) => {
      const line = lines()[lineNumber - 1];
      if (line === undefined) throw new Error('Illegal value for lineNumber');
      return line.length + 1;
    };
    return named('a model', {
      getLineCount: () => viewers.lineCount(id, isModified),
      getLineMaxColumn: maxColumn,
      getFullModelRange: () => {
        const last = viewers.lineCount(id, isModified);
        return { startLineNumber: 1, startColumn: 1, endLineNumber: last, endColumn: maxColumn(last) };
      },
    });
  }

  function makeSide(viewers, id, isModified, replaced) {
    const model = makeModel(viewers, id, isModified);
    const element = () => viewers.element(id, isModified);
    return named('an editor', {
      getModel: () => model,
      getValue: () => viewers.text(id, isModified),
      getDomNode: element,
      getLayoutInfo: () => {
        const { offsetWidth, offsetHeight } = element();
        return { width: offsetWidth, height: offsetHeight };
      },
      getScrollTop: () => viewers.scrollTop(id, isModified),
      setScrollTop: (scrollTop) => viewers.scrollTo(id, isModified, scrollTop),
      getScrollHeight: () => viewers.scrollHeight(id, isModified),
      getTopForLineNumber: (lineNumber) => viewers.lineTop(id, isModified, lineNumber),
      getVisibleRanges: () => viewers.visibleLines(id, isModified)
        .map(([start, afterLast]) => ({ startLineNumber: start, endLineNumber: afterLast - 1 })),
      getPosition: () => {
        const [lineNumber, column] = viewers.cursor(id, isModified);
        return { lineNumber, column };
      },
      getSelection: () => {
        const [startLineNumber, startColumn, endLineNumber, endColumn] = viewers.selection(id, isModified);
        return { startLineNumber, startColumn, endLineNumber, endColumn };
      },
      setSelection: ({ startLineNumber, startColumn, endLineNumber, endColumn }) =>
        viewers.select(id, isModified, startLineNumber, startColumn, endLineNumber, endColumn),
      focus: () => viewers.focus(id, isModified),
      hasTextFocus: () => {
        const focused = document.activeElement;
        // The search field is inside the editor too, and is not its text.
        return Boolean(focused?.classList.contains('native-edit-context')) && element().contains(focused);
      },
      getOption: (option) => {
        if (option !== WRAPPING_INFO) throw new Error(`rig: the stand-in for monaco has no option ${option}`);
        return named('wrappingInfo', { isViewportWrapping: viewers.wraps(id, isModified) });
      },
      getRawOptions: () => named('the raw options', { fontFamily: viewers.fontFamily(id, isModified) }),
      onDidChangeModel: (listener) => listen(replaced, listener),
    });
  }

  function makeDiffEditor(viewers, id) {
    const replaced = new Set();
    const compared = new Set();
    const original = makeSide(viewers, id, false, replaced);
    const modified = makeSide(viewers, id, true, replaced);
    const editor = named('a diff editor', {
      getOriginalEditor: () => original,
      getModifiedEditor: () => modified,
      getContainerDomNode: () => viewers.element(id, true).closest('.monaco-diff-editor').parentElement,
      getLineChanges: () => viewers.lineChanges(id, true),
      onDidUpdateDiff: (listener) => listen(compared, listener),
      waitForDiff: async () => {
        while (viewers.isComparing(id, true)) {
          await new Promise((resolve) => {
            const hearing = listen(compared, () => {
              hearing.dispose();
              resolve();
            });
          });
        }
      },
    });
    return { editor, replaced, compared };
  }

  function getDiffEditors() {
    // It comes with the app's first drawing. Until then there is no editor either.
    const viewers = window.__portDiffViewers;
    if (!viewers) return [];
    if (!isListening) {
      isListening = true;
      viewers.listen((id, what) => {
        const heard = known.get(id);
        if (heard) tell(heard[what]);
      });
    }
    const ids = viewers.ids();
    for (const id of known.keys()) if (!ids.includes(id)) known.delete(id);
    return ids.map((id) => {
      if (!known.has(id)) known.set(id, makeDiffEditor(viewers, id));
      return known.get(id).editor;
    });
  }

  window.__monaco = named('monaco', {
    editor: named('monaco.editor', {
      getDiffEditors,
      EditorOption: named('EditorOption', { wrappingInfo: WRAPPING_INFO }),
    }),
  });
}
