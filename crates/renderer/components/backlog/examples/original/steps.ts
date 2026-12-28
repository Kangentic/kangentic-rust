// The steps of a walk, by short names.
import type { GivenFile, Step, Walk } from './walk';

export const click = (name: string): Step => ({ click: name });
export const doubleClick = (name: string): Step => ({ doubleClick: name });
export const contextMenu = (name: string): Step => ({ contextMenu: name });
export const clickText = (text: string): Step => ({ clickText: text });
export const scroll = (to: number): Step => ({ scroll: to });
export const type = (name: string, text: string): Step => ({ type: [name, text] });
export const key = (name: string, pressed: string): Step => ({ key: [name, pressed] });
export const enter = (name: string): Step => key(name, 'Enter');
export const blur = (name: string): Step => ({ blur: name });
export const answer = (channel: string, value: unknown): Step => ({ answer: [channel, value] });
export const refuse = (channel: string, message: string): Step => ({ refuse: [channel, message] });
export const press = (name: string): Step => ({ press: name });
export const escape: Step = { keyOnPage: 'Escape' };
export const focus = (name: string): Step => ({ focus: name });
export const down = (name: string): Step => ({ down: name });
export const moveTo = (x: number, y: number): Step => ({ moveTo: [x, y] });
export const up: Step = { up: true };
export const remove: Step = { remove: true };
export const submit: Step = { submit: true };
export const ctrl = (pressed: string): Step => ({ ctrl: pressed });
export const dragOver = (name: string): Step => ({ dragOver: name });
export const dragLeave = (name: string): Step => ({ dragLeave: name });
export const drop = (name: string, ...files: GivenFile[]): Step => ({ drop: [name, files] });
export const paste = (name: string, ...files: GivenFile[]): Step => ({ paste: [name, files] });
export const pasteText = (name: string, text: string): Step => ({ pasteText: [name, text] });
export const hover = (name: string): Step => ({ hover: name });
export const leave = (name: string): Step => ({ leave: name });
export const frame: Step = { frame: true };

export const walk = (draw: string) => (name: string, steps: Step[], props?: Record<string, unknown>): Walk => ({ name: `${draw}: ${name}`, draw, ...(props && { props }), steps });
export const inBrowser = (one: Walk): Walk => ({ ...one, inBrowser: true });
