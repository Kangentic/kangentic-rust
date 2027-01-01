(() => {
  const root = document.documentElement;
  const body = document.body;
  if (!body) return null;
  const token = (kind, index) => 'kng' + kind + 'NONCEn' + index + 'e';
  const references = [];
  const inlineStyles = [];
  const asStyle = (element, value) => { inlineStyles.push(value); element.setAttribute('style', token('style', inlineStyles.length - 1)); };
  const rootStyle = getComputedStyle(root);
  const bodyStyle = getComputedStyle(body);
  const painted = (style) => style.backgroundImage !== 'none' || !/^(transparent|rgba\(.*, 0\))$/.test(style.backgroundColor);
  const rulesOf = (sheet) => { try { return Array.from(sheet.cssRules).map((rule) => rule.cssText).join('\n'); } catch { return ''; } };

  const styles = [];
  for (const element of document.querySelectorAll('style, link[rel~="stylesheet" i]')) {
    if (element.sheet && element.sheet.disabled) continue;
    const media = element.getAttribute('media') || '';
    if (element.localName === 'link') { styles.push({ css: null, href: element.getAttribute('href') || '', media }); continue; }
    const type = (element.getAttribute('type') || '').trim().toLowerCase();
    if (type !== '' && type !== 'text/css') continue;
    // A script can fill an empty sheet through its rules, which its text never shows.
    const written = element.textContent || '';
    styles.push({ css: written.trim() === '' && element.sheet ? rulesOf(element.sheet) : written, href: null, media });
  }
  for (const sheet of document.adoptedStyleSheets || []) styles.push({ css: rulesOf(sheet), href: null, media: '' });

  const scripts = Array.from(document.querySelectorAll('script'))
    .filter((script) => /^(|module|(text|application)\/(java|ecma)script)$/i.test((script.getAttribute('type') || '').trim()))
    .map((script) => ({ source: script.getAttribute('src'), text: script.textContent || '' }));
  const handled = [root, body, ...body.querySelectorAll('*')].some((element) => Array.from(element.attributes)
    .some((attribute) => /^on/i.test(attribute.name) && !/^on(load|error)$/i.test(attribute.name)));
  // A form can run a script too, through its address.
  const submitsScript = Array.from(body.querySelectorAll('[action], [formaction]')).some((element) => ['action', 'formaction']
    .some((name) => /^javascript:/i.test((element.getAttribute(name) || '').replace(/[\u0000-\u0020]/g, ''))));
  const needsItsPage = handled || submitsScript || body.localName !== 'body'
    || document.querySelector('iframe, frame, object, embed, canvas, video, audio, portal') !== null
    || Array.from(body.querySelectorAll('*')).some((element) => element.shadowRoot !== null);

  const copy = body.cloneNode(true);
  // Paired before anything is removed, since both lists are in the page's order.
  const live = Array.from(body.querySelectorAll('input, textarea, select, img'));
  Array.from(copy.querySelectorAll('input, textarea, select, img')).forEach((element, index) => {
    const shown = live[index];
    if (element.localName === 'img') {
      if (element.hasAttribute('srcset') || (element.parentElement && element.parentElement.localName === 'picture')) {
        if (shown.currentSrc) element.setAttribute('src', shown.currentSrc);
        element.removeAttribute('srcset');
        element.removeAttribute('sizes');
      }
      element.removeAttribute('loading');
    } else if (element.localName === 'textarea') element.textContent = shown.value;
    else if (element.localName === 'select') Array.from(element.options).forEach((option, optionIndex) => option.toggleAttribute('selected', shown.options[optionIndex].selected));
    else if (element.type === 'checkbox' || element.type === 'radio') element.toggleAttribute('checked', shown.checked);
    else if (element.type !== 'file') element.setAttribute('value', shown.value);
  });
  for (const element of copy.querySelectorAll('script, noscript, style, link, template, meta, base, title, picture > source')) element.remove();
  const comments = document.createTreeWalker(copy, NodeFilter.SHOW_COMMENT);
  const found = [];
  while (comments.nextNode()) found.push(comments.currentNode);
  for (const comment of found) comment.remove();

  for (const element of copy.querySelectorAll('*')) {
    for (const attribute of Array.from(element.attributes)) {
      const name = attribute.name.toLowerCase();
      const value = attribute.value;
      if (name.startsWith('on') || name === 'autofocus') element.removeAttribute(attribute.name);
      else if (name === 'style') asStyle(element, value);
      else if (['src', 'href', 'xlink:href', 'background', 'srcset'].includes(name) && value.trim() !== '' && !value.trim().startsWith('#')) {
        // A link goes nowhere beside the board, and one to the web stays a link.
        if (element.localName === 'a' || element.localName === 'area') {
          if (!/^(https?|mailto|tel):/i.test(value.trim())) element.setAttribute(attribute.name, '#');
          continue;
        }
        references.push(value.trim());
        element.setAttribute(attribute.name, token('reference', references.length - 1));
      }
    }
  }
  const own = (element) => Array.from(element.attributes).filter((attribute) => !/^on/i.test(attribute.name)).map((attribute) => [attribute.name, attribute.value]);
  return {
    rootAttributes: own(root),
    bodyAttributes: own(body),
    rootFontSize: rootStyle.fontSize,
    bodyBackground: !painted(rootStyle) && painted(bodyStyle) ? bodyStyle.background : null,
    plainWhite: !painted(rootStyle) && !painted(bodyStyle),
    styles,
    html: copy.innerHTML,
    references,
    inlineStyles,
    scripts,
    needsItsPage,
  };
})()
