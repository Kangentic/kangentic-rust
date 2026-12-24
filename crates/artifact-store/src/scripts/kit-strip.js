if (styles.every((sheet) => sheet.css !== null)) {
    const namedAttributes = new Set();
    for (const sheet of styles) for (const match of sheet.css.matchAll(/\[\s*((?:data|aria)-[\w-]+)/gi)) namedAttributes.add(match[1].toLowerCase());
    inCopy('*').forEach((node) => { for (const attribute of Array.from(node.attributes)) { const name = attribute.name.toLowerCase(); if (/^(data|aria)-/.test(name) && !name.startsWith('data-kng') && name !== 'data-kangentic-left-out' && !namedAttributes.has(name)) node.removeAttribute(attribute.name); } });
  }
