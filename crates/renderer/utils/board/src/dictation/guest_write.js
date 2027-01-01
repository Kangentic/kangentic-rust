(value, caret, previousLength) => {
  const active = document.activeElement;
  if (!active) return false;
  if (active.isContentEditable) {
    // Same route as the host path: select back over our own last insertion and
    // replace it, so a revised partial does not stack up. setting textContent
    // would wreck the surrounding markup and tell no framework anything.
    const selection = window.getSelection();
    if (!selection) return false;
    for (let index = 0; index < previousLength; index += 1) {
      selection.modify('extend', 'backward', 'character');
    }
    if (!value) {
      if (previousLength > 0) document.execCommand('delete');
      return true;
    }
    return document.execCommand('insertText', false, value);
  }
  const tag = active.tagName;
  if (tag !== 'INPUT' && tag !== 'TEXTAREA') return false;
  const prototype = tag === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(prototype, 'value').set;
  setter.call(active, value);
  try { active.setSelectionRange(caret, caret); } catch (error) { /* type refuses selection */ }
  active.dispatchEvent(new Event('input', { bubbles: true }));
  return true;
}