(async () => {
  // A picture or font still loading is read as missing and written blank, so wait for what has
  // started, never longer than a bound. A lazy picture off screen starts nothing and is not waited for.
  const settling = [document.fonts.ready, ...Array.from(document.images)
    .filter((image) => !image.complete && image.loading !== 'lazy')
    .map((image) => new Promise((resolve) => { image.addEventListener('load', resolve, { once: true }); image.addEventListener('error', resolve, { once: true }); }))];
  await Promise.race([Promise.all(settling), new Promise((resolve) => setTimeout(resolve, 3000))]);
  const absolute = (value) => { try { return new URL(value, document.baseURI).href; } catch { return null; } };
  const styles = [];
  const harnessMark = "data-kangentic-harness";
  const readSheet = (sheet, conditions, root) => {
    if (!sheet || sheet.disabled) return;
    // A sheet the page's harness added dresses the page for its host and is not the app's.
    if (sheet.ownerNode && sheet.ownerNode.nodeType === 1 && sheet.ownerNode.hasAttribute(harnessMark)) return;
    const within = sheet.media && sheet.media.mediaText ? conditions.concat('@media ' + sheet.media.mediaText) : conditions;
    const base = sheet.href || document.baseURI;
    let rules;
    try { rules = Array.from(sheet.cssRules); }
    catch { if (sheet.href) styles.push({ css: null, base, conditions: within, root }); return; }
    let texts = [];
    const flush = () => { if (texts.length > 0) styles.push({ css: texts.join('\n'), base, conditions: within, root }); texts = []; };
    for (const rule of rules) {
      // A browser takes no font from a shadow root's styles.
      if (root > 0 && rule instanceof CSSFontFaceRule) continue;
      if (!(rule instanceof CSSImportRule)) { texts.push(rule.cssText); continue; }
      flush();
      const imported = within.slice();
      if (rule.supportsText) imported.push('@supports (' + rule.supportsText + ')');
      if (rule.layerName !== null && rule.layerName !== undefined) imported.push('@layer ' + rule.layerName);
      // From the rule: Chromium 156 leaves the imported sheet's own media empty. A later one fills it in, and the same query twice changes nothing.
      if (rule.media.mediaText) imported.push('@media ' + rule.media.mediaText);
      readSheet(rule.styleSheet, imported, root);
    }
    flush();
  };
  const taken = performance.getEntriesByType('resource');
  const names = new Set(taken.map((entry) => entry.name.split('#')[0]));
  const uncounted = (address) => /^https?:/i.test(address || '') && !names.has(address.split('#')[0]);
  const cleared = taken.length === 0 || Array.from(document.images).some((image) => image.naturalWidth > 0 && uncounted(image.currentSrc))
    || Array.from(document.styleSheets).some((sheet) => uncounted(sheet.href));
  const loaded = taken.length >= 250 || cleared ? null : Array.from(names);
  const fontRanges = Array.from(document.fonts).filter((face) => face.status === 'loaded').map((face) => face.unicodeRange);
  // Copied into a document that runs nothing, so no web component starts again in the copy.
  const still = document.implementation.createHTMLDocument('');
  const clone = still.importNode(document.documentElement, true);
  const ownMarks = '[data-kangentic-annotations], [data-kangentic-inspector], [' + harnessMark + ']';
  // The page and each shadow root in it, beside its copy: a search of the page does not enter a root.
  const liveRoots = [];
  const roots = [];
  const addRoot = (liveRoot, root) => {
    const index = roots.length;
    liveRoots.push(liveRoot); roots.push(root);
    for (const sheet of [...liveRoot.styleSheets, ...liveRoot.adoptedStyleSheets]) readSheet(sheet, [], index);
    const copies = Array.from(root.querySelectorAll('*'));
    Array.from(liveRoot === document ? document.documentElement.querySelectorAll('*') : liveRoot.querySelectorAll('*')).forEach((live, place) => {
      if (!live.matches(':defined')) copies[place].classList.add('kng-undefined');
      if (!live.shadowRoot || live.closest(ownMarks)) return;
      const template = still.createElement('template');
      template.setAttribute('shadowrootmode', 'open');
      template.content.append(...Array.from(live.shadowRoot.childNodes, (node) => still.importNode(node, true)));
      addRoot(live.shadowRoot, template.content);
      copies[place].prepend(template);
    });
  };
  addRoot(document, clone);
  const inLive = (selector) => liveRoots.flatMap((root) => Array.from(root.querySelectorAll(selector)));
  const inCopy = (selector) => roots.flatMap((root) => Array.from(root.querySelectorAll(selector)));
  const liveImages = inLive('img');
  const liveCanvases = inLive('canvas');
  const liveFields = inLive('input, textarea, select');
  const liveFrames = inLive('iframe, frame, object, embed');
  // Listed before any is replaced: an object holds its fallback, so taking one out would shift the pairs after it.
  const clonedCanvases = inCopy('canvas');
  const clonedFields = inCopy('input, textarea, select');
  inCopy('img').forEach((node, index) => {
    const live = liveImages[index];
    if (!live || !live.currentSrc) return;
    // A picture picked from a srcset has the size its density gives it, which its file alone does not say.
    if (live.currentSrc !== live.src && live.naturalWidth > 0 && !node.hasAttribute('width') && !node.hasAttribute('height')) node.setAttribute('width', String(live.naturalWidth));
    node.setAttribute('src', live.currentSrc);
  });
  inCopy('iframe, frame, object, embed').forEach((node, index) => {
    const live = liveFrames[index];
    const place = live ? live.getBoundingClientRect() : null;
    const seen = live && live.clientWidth > 1 && live.clientHeight > 1 && place.right + scrollX > 0 && place.bottom + scrollY > 0
      && live.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true });
    if (!seen) { node.remove(); return; }
    const address = live.getAttribute('src') || live.getAttribute('data');
    let host = '';
    try { const url = new URL(address, document.baseURI); if (address && /^https?:$/.test(url.protocol)) host = url.hostname; } catch {}
    const computed = getComputedStyle(live);
    const box = document.createElement('div');
    box.setAttribute('data-kangentic-left-out', host);
    for (const name of ['position', 'top', 'left', 'margin', 'float', 'z-index', 'transform', 'vertical-align']) box.style.setProperty(name, computed.getPropertyValue(name));
    box.style.cssText += ';box-sizing:border-box;flex:none;overflow:hidden;align-items:center;justify-content:center;text-align:center;padding:4px;'
      + 'border:1px dashed #8c959f;background:#f6f8fa;color:#57606a;font:13px/1.4 system-ui,sans-serif;'
      + 'display:' + (computed.display.startsWith('inline') ? 'inline-flex' : 'flex') + ';width:' + live.offsetWidth + 'px;height:' + live.offsetHeight + 'px';
    node.replaceWith(box);
  });
  const frameset = clone.querySelector('frameset');
  if (frameset) {
    const body = document.createElement('body');
    body.append(...frameset.querySelectorAll('[data-kangentic-left-out]'));
    frameset.replaceWith(body);
  }
  clonedCanvases.forEach((node, index) => {
    const live = liveCanvases[index];
    try {
      const image = document.createElement('img');
      image.src = live.toDataURL();
      image.width = live.width; image.height = live.height;
      image.setAttribute('style', node.getAttribute('style') || '');
      image.className = node.className;
      node.replaceWith(image);
    } catch { node.remove(); }
  });
  clonedFields.forEach((node, index) => {
    const live = liveFields[index];
    if (!live) return;
    if (node.tagName === 'TEXTAREA') node.textContent = live.value;
    else if (node.tagName === 'SELECT') Array.from(node.options).forEach((option, optionIndex) => { if (optionIndex === live.selectedIndex) option.setAttribute('selected', ''); else option.removeAttribute('selected'); });
    else if (live.type === 'checkbox' || live.type === 'radio') { if (live.checked) node.setAttribute('checked', ''); else node.removeAttribute('checked'); }
    else node.setAttribute('value', live.value);
  });
  inCopy(ownMarks).forEach((node) => node.remove());
  /*mark*/
  /*clean-copy*/
  /*strip*/
  roots.forEach((root, index) => {
    if (root === clone || !styles.some((style) => style.root === index)) return;
    // In the place of the root's own, so a rule that counts its elements counts the same.
    const own = root.querySelector('style, link[rel~="stylesheet"]');
    const style = document.createElement('style'); style.setAttribute('data-kng', String(index));
    if (own) own.replaceWith(style); else root.append(style);
  });
  inCopy('script, noscript, style:not([data-kng]), link[rel~="stylesheet"], link[rel~="preload"], link[rel~="modulepreload"], link[rel~="prefetch"], base, meta[http-equiv]').forEach((node) => node.remove());
  inCopy('*').forEach((node) => { for (const attribute of Array.from(node.attributes)) { if (/^on/i.test(attribute.name)) node.removeAttribute(attribute.name); } });
  const images = [];
  const leaveToken = (node, name, value) => {
    const address = value ? absolute(value) : null;
    if (!address || address.startsWith('data:')) return;
    node.setAttribute(name, 'kng-image-' + images.length);
    images.push(address);
  };
  inCopy('img, source').forEach((node) => {
    node.removeAttribute('srcset'); node.removeAttribute('loading');
    leaveToken(node, 'src', node.getAttribute('src'));
  });
  inCopy('video[poster]').forEach((node) => leaveToken(node, 'poster', node.getAttribute('poster')));
  inCopy('image').forEach((node) => {
    const value = node.getAttribute('href') || node.getAttribute('xlink:href');
    node.removeAttribute('xlink:href');
    if (value) node.setAttribute('href', value);
    leaveToken(node, 'href', value);
  });
  const attributeStyles = [];
  inCopy('[style*="url("]').forEach((node) => {
    attributeStyles.push(node.getAttribute('style'));
    node.setAttribute('style', 'kng-style-' + (attributeStyles.length - 1));
  });
  /*collect*/
  let head = clone.querySelector('head');
  if (!head) { head = document.createElement('head'); clone.insertBefore(head, clone.firstChild); }
  const charset = document.createElement('meta'); charset.setAttribute('charset', 'utf-8'); head.insertBefore(charset, head.firstChild);
  const style = document.createElement('style'); style.setAttribute('data-kng', '0'); head.appendChild(style);
  return { html: '<!doctype html>\n' + clone.outerHTML, images, styles, attributeStyles, base: document.baseURI, loaded, fontRanges, title: document.title || '', width: window.innerWidth/*result*/ };
})()
