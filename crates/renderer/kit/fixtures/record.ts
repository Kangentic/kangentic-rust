// What `lucide-react` draws. src/icon has to draw the same.
import { Layers, LoaderCircle, Pin, TriangleAlert } from 'lucide-react';
import type { LucideProps } from 'lucide-react';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';

/** The attributes of the first element by name, and what is inside it. An attribute's place says nothing. */
const parts = (html: string) => {
  const tag = html.slice(0, html.indexOf('>'));
  const attributes = [...tag.matchAll(/([\w-]+)="([^"]*)"/g)]
    .map(([, name, value]) => [name, value.replaceAll('&quot;', '"').replaceAll('&amp;', '&')])
    .sort(([one], [other]) => (one < other ? -1 : 1));
  // `<path d=""></path>` and `<path d=""/>` are one element.
  return { attributes: Object.fromEntries(attributes), inside: html.slice(tag.length + 1).replace(/><\/(path|rect|circle|line)>/g, '/>') };
};
const ICONS = { Layers, LoaderCircle, Pin, TriangleAlert };

export default {
  icon: {
    call: (name: keyof typeof ICONS, props: LucideProps) => parts(renderToStaticMarkup(createElement(ICONS[name], props))),
    inputs: [
      ['Layers', {}],
      ['LoaderCircle', { size: 12, strokeWidth: 2.5, className: 'animate-spin' }],
      ['TriangleAlert', { size: 14, className: 'shrink-0 text-danger shrink-0' }],
      ['Pin', { size: 14, strokeWidth: 1.75, fill: 'currentColor' }],
      ['Pin', { size: 12, 'aria-label': 'Pinned "here" & now' }],
      ['Pin', { role: 'img' }],
      ['Layers', { 'aria-hidden': 'false' }],
      ['Layers', { 'data-testid': 'layers' }],
    ],
  },
};
