/**
 * Draws components of a task's window with React and plays steps on them.
 *
 * A step's answer is what was asked in it, and then how the page changed: `['html', from, gone, lines]` says that
 * `gone` lines after the first `from` are now `lines`. A line is a tag or a text. Every scene knows these steps besides
 * those of `play`: `['show', props]` draws, `['gone']` takes it away, and `['click', name, options]` clicks what has this
 * test id or label. `options` can hold `at`, for one of several, and the keys that are held. `['type', name, text]`
 * leaves a field with this text, `['ended', name]` ends an element's own animation, `['press', name]` presses the button
 * of the mouse on an element, `['enter', name, at]` moves the mouse over one, and `['key', name, key]` presses a key in one.
 * `['drag', name, 'over']` drags a file over one. It can also `leave` and `drop`. `['point', name, percent]` moves the
 * pointer to this part of an element's width.
 *
 * What a portal draws stays in its place: `scripts/port-record.mjs` sees to that.
 */
import { elements } from './first';
import { endings, page, play, replaceGlobals, type Scene, type Step } from '../../../../../../hooks/fixtures/record/page';
import { body, PageElement } from '../../../../../../stores/board/fixtures/record/pop-out-page';
import { i18n } from '@lingui/core';
import { I18nProvider } from '@lingui/react';
import { Component, type ReactNode } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { TaskDetailHostProvider, type TaskDetailHostValue } from '../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { useConfigStore } from '../../../../../../../../src/renderer/stores/config-store';
import { usePopOutStore } from '../../../../../../../../src/renderer/stores/pop-out-store';
import { useProjectStore } from '../../../../../../../../src/renderer/stores/project-store';
import { useSessionStore } from '../../../../../../../../src/renderer/stores/session-store';
import { useToastStore } from '../../../../../../../../src/renderer/stores/toast-store';
import { HOST } from './scene';
import { forgetPanes, listen } from '../stand-ins/parts';

/** The moment every scene starts at. */
const NOW = Date.parse('2026-10-20T18:00:00.000Z');

const kebab = (name: string) => name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);

/** What React gave an element. */
const given = (element: PageElement) => (element as unknown as Record<string, Record<string, unknown>>)[Object.keys(element).find((member) => member.startsWith('__reactProps')) as string];

/** The page as lines, with the attributes of a tag by name. An icon is known by its class, so its lines are left out. */
function lines(node: PageElement, found: string[] = []): string[] {
  let endsInText = false;
  for (const child of node.childNodes) {
    if (!(child instanceof PageElement)) {
      const text = (child as unknown as { nodeValue: string }).nodeValue;
      if (endsInText) found.push(`${found.pop()}${text}`);
      else if (text) found.push(`"${text}`);
      endsInText ||= text !== '';
      continue;
    }
    endsInText = false;
    const attributes = [...child.attributes].map(([name, value]) => [name.toLowerCase(), value]);
    // React sets these on the element itself. The height of a text is measured, and nothing has a size here.
    const isField = child.tagName === 'input' || child.tagName === 'textarea';
    if (isField) attributes.push(...['type', 'value'].filter((name) => given(child)[name] !== undefined).map((name) => [name, String(given(child)[name])]));
    const { cssText, ...styles } = (isField ? {} : child.style) as Record<string, unknown>;
    const style = [cssText, ...Object.entries(styles).filter(([, value]) => typeof value === 'string' && value !== '').map(([name, value]) => `${kebab(name)}:${String(value)}`)].filter(Boolean).join(';');
    if (style) attributes.push(['style', style]);
    const written = attributes
      .map(([name, value]) => `${name}=${name === 'class' ? value.split(/\s+/).filter(Boolean).join(' ') : value}`)
      .sort((left, right) => (left < right ? -1 : 1));
    found.push([`<${child.tagName}`, ...written].join(' | '));
    if (child.tagName !== 'svg' && !isField) lines(child, found);
    found.push(`</${child.tagName}`);
  }
  return found;
}

/**
 * Tells the element with this name of an event, and what is around it until one stops it. A name is a test id, a
 * label, a `data-` attribute, a tag as `<button`, or a text of its own as `"Edit`.
 */
function tell(handler: string, name: string, { stopPropagation, ...event }: { stopPropagation?: () => void } & object, at = 0): void {
  const hasText = ({ childNodes }: PageElement) => name.startsWith('"') && childNodes.some((child) => (child as unknown as { nodeValue?: string }).nodeValue === name.slice(1));
  const target = all(body).filter((element) => hasText(element) || isCalled(element, name))[at];
  if (!target) throw new Error(`nothing is called ${name}`);
  let isStopped = false;
  let hasHeard = false;
  const stop = () => { isStopped = true; stopPropagation?.(); };
  const isAlone = handler === 'onMouseEnter';
  for (let element: PageElement | null = target; element && !isStopped && given(element) !== undefined; element = isAlone ? null : element.parentNode) {
    const listener = given(element)[handler] as ((event: object) => void) | undefined;
    hasHeard ||= listener !== undefined;
    listener?.({ target, currentTarget: element, preventDefault: () => undefined, ...event, stopPropagation: stop });
  }
  if (!hasHeard) throw new Error(`${name} has no ${handler}`);
}

const isCalled = ({ tagName, attributes }: PageElement, name: string) => attributes.get('data-testid') === name || attributes.get('aria-label') === name || (name.startsWith('data-') && attributes.has(name)) || `<${tagName}` === name;
const all = (element: PageElement): PageElement[] => element.elements.flatMap((child) => [child, ...all(child)]);

/** Shows what a component threw, as the window around it does. */
class Boundary extends Component<{ children: ReactNode }, { message: string | null }> {
  state = { message: null };
  static getDerivedStateFromError(error: Error) { return { message: error.message }; }
  render() { return this.state.message === null ? this.props.children : <p>{'failed'}</p>; }
}

export interface Drawn<Props> {
  view: (props: Props) => ReactNode;
  /** Steps that only these components know. */
  steps?: (scene: Scene) => Record<string, (...values: never[]) => unknown>;
}

export function playDrawn<Props>({ view, steps }: Drawn<Props>): (played: Step[]) => Promise<unknown[]> {
  return async (played) => {
    // A look after each step, when all that it leads to has happened.
    const answers = await play(played.flatMap((step): Step[] => [step, ['look']]), (scene) => {
      const { note } = scene;
      Object.assign(page, elements);
      Date.now = () => NOW + performance.now();
      const { error } = console;
      console.error = () => note('error');
      replaceGlobals({ navigator: { clipboard: { writeText: (text: string) => { note('copied', text); return Promise.resolve(); } } } });
      listen(note);
      forgetPanes();
      useProjectStore.setState({ currentProject: { id: 'p1', path: '/mock/project' } } as never);
      useToastStore.setState({ toasts: [] });
      useSessionStore.setState({ ...useSessionStore.getInitialState() });
      usePopOutStore.setState({ openInstanceKeys: {} } as never);
      useConfigStore.setState({ ...useConfigStore.getInitialState() });
      for (const child of [...body.childNodes]) child.remove();
      const container = new PageElement('main');
      body.appendChild(container);
      let root: Root | null = createRoot(container as unknown as HTMLElement);
      const leave = () => { flushSync(() => root?.unmount()); root = null; console.error = error; };
      endings.push(leave);
      let shown: string[] = [];
      return {
        show: (props: Props) => {
          root?.render(
            <I18nProvider i18n={i18n}>
              <TaskDetailHostProvider value={HOST as unknown as TaskDetailHostValue}><Boundary>{view(props)}</Boundary></TaskDetailHostProvider>
            </I18nProvider>,
          );
        },
        gone: leave,
        look: () => {
          const now = lines(container);
          if (now.join('\n') === shown.join('\n')) return;
          let from = 0;
          while (from < now.length && now[from] === shown[from]) from += 1;
          let same = 0;
          while (same < Math.min(now.length, shown.length) - from && now.at(-1 - same) === shown.at(-1 - same)) same += 1;
          note('html', from, shown.length - from - same, now.slice(from, now.length - same));
          shown = now;
        },
        click: (name: string, { at = 0, ...keys }: { at?: number } = {}) => {
          tell('onClick', name, { shiftKey: false, ctrlKey: false, metaKey: false, altKey: false, ...keys }, at);
        },
        type: (name: string, value: string) => {
          tell('onChange', name, { target: { value } });
        },
        ended: (name: string) => {
          tell('onAnimationEnd', name, {});
        },
        press: (name: string) => {
          tell('onMouseDown', name, { button: 0 });
        },
        enter: (name: string, at = 0) => {
          tell('onMouseEnter', name, {}, at);
        },
        drag: (name: string, does: 'over' | 'leave' | 'drop') => {
          tell({ over: 'onDragOver', leave: 'onDragLeave', drop: 'onDrop' }[does], name, {});
        },
        point: (name: string, percent: number) => {
          tell('onPointerMove', name, { clientX: percent, currentTarget: { getBoundingClientRect: () => ({ left: 0, width: 100 }) } });
        },
        key: (name: string, key: string) => {
          tell('onKeyDown', name, { key, preventDefault: () => note('prevented'), stopPropagation: () => note('stopped') });
        },
        popOuts: (keys: string[]) => usePopOutStore.setState({ openInstanceKeys: Object.fromEntries(keys.map((key) => [key, true])) } as never),
        ...steps?.(scene),
      };
    });
    return played.map((_, index) => [...(answers[index * 2] as unknown[]), ...(answers[index * 2 + 1] as unknown[])]);
  };
}
