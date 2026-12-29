(() => {
  const heard = [];
  const name = (target) => target.id || target.localName || 'page';
  for (const kind of ['keydown', 'keypress', 'keyup']) {
    document.addEventListener(kind, (event) => {
      const held = ['ctrlKey', 'shiftKey', 'altKey', 'metaKey'].filter((key) => event[key]).join(' ');
      heard.push([kind, name(event.composedPath()[0]), event.key, event.code, event.keyCode, event.location, event.repeat, held]);
      // Else the page would leave, or the browser would scroll or go back.
      if (event.key === 'F5' || (event.altKey && event.key === 'ArrowLeft')) event.preventDefault();
    }, true);
  }
  for (const kind of ['beforeinput', 'input', 'change', 'click', 'focusin', 'focusout', 'submit']) {
    document.addEventListener(kind, (event) => {
      if (kind === 'submit') event.preventDefault();
      heard.push([kind, name(event.composedPath()[0]), event.inputType ?? '', event.data ?? '', event.isTrusted]);
    }, true);
  }
  window.written = () => ({
    heard: [...heard],
    active: name(document.activeElement),
    fields: [...document.querySelectorAll('#fills input, #fills textarea')].map((field) => field.value),
    checked: [...document.querySelectorAll('input:checked')].map((field) => field.id),
    options: [...document.querySelectorAll('#fills option:checked')].map((option) => option.textContent),
    rich: document.getElementById('i-rich').textContent,
    selection: [document.getElementById('i-text').selectionStart, document.getElementById('i-text').selectionEnd],
  });
})();
