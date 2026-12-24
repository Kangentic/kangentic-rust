(() => {
  const active = document.activeElement;
  if (!active) return { eligible: false, reason: 'none' };
  const tag = active.tagName;
  const rect = active.getBoundingClientRect();
  // A rich-text host qualifies, and is reported before the input checks below
  // because it has neither a tagName nor a type they would recognise.
  if (active.isContentEditable) {
    return {
      eligible: true,
      reason: 'ok',
      richText: true,
      value: '',
      selectionStart: 0,
      selectionEnd: 0,
      rect: { left: rect.left, top: rect.top, width: rect.width, height: rect.height },
    };
  }
  // The rect comes back even on a refusal, so the chip can sit against the field
  // the user is actually looking at while it explains why nothing is happening.
  const box = { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
  if (tag !== 'INPUT' && tag !== 'TEXTAREA') return { eligible: false, reason: 'none' };
  const type = tag === 'TEXTAREA' ? 'textarea' : (active.type || '').toLowerCase();
  if (type === 'password') return { eligible: false, reason: 'password', rect: box };
  if (active.disabled || active.readOnly) return { eligible: false, reason: 'not-text', rect: box };
  const accepted = ['', 'text', 'search', 'url', 'email', 'tel', 'textarea'];
  if (accepted.indexOf(type) === -1) return { eligible: false, reason: 'not-text', rect: box };
  return {
    eligible: true,
    reason: 'ok',
    richText: false,
    value: active.value == null ? '' : String(active.value),
    selectionStart: active.selectionStart == null ? String(active.value || '').length : active.selectionStart,
    selectionEnd: active.selectionEnd == null ? String(active.value || '').length : active.selectionEnd,
    rect: { left: rect.left, top: rect.top, width: rect.width, height: rect.height },
  };
})()