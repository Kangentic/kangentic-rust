import type { BrowserCrashKind } from '../../../../../src/shared/browser/browser-crash';
import type { GuestBrowserShortcut } from '../../../../../src/shared/browser/browser-pane-guest-shortcuts';
import type { BrowserAnnotation, BrowserAnnotationDraft, BrowserAnnotationItem, BrowserAnnotationPoint, BrowserAnnotationSendInput, BrowserAnnotationStroke, BrowserAnnotationViewport, BrowserCaptureInput, BrowserDownloadDone, BrowserOffscreenSurface, BrowserPaneOpenPurpose, BrowserPaneRegisterInput, BrowserPaneVisibility, BrowserPickedElement, BrowserViewportOverride, CommandTerminalBrowserState, GuestMouseButtonEvent } from '../../../../../src/shared/types';

export const samples = {
  GuestMouseButtonEvent: [
    { webContentsId: 1.5, button: 'forward', phase: 'up', at: 1.5 },
    { webContentsId: 0, button: 'back', phase: 'down', at: 0 },
  ] satisfies GuestMouseButtonEvent[],
  BrowserPickedElementRect: [
    { x: 1.5, y: 1.5, width: 1.5, height: 1.5 },
    { x: 0, y: 0, width: 0, height: 0 },
  ] satisfies NonNullable<BrowserPickedElement['rect']>[],
  BrowserPickedElementAncestor: [
    { tagName: 'text 2', id: 'text 3', classes: ['text 4'], testId: 'text 5', role: 'text 6' },
    { tagName: 'text 7', classes: [] },
  ] satisfies NonNullable<BrowserPickedElement['ancestors']>[number][],
  BrowserPickedElement: [
    { selector: 'text 8', tagName: 'text 9', id: 'text 0', classes: ['text 1'], testId: 'text 2', ariaLabel: 'text 3', role: 'text 4', accessibleName: 'text 5', text: 'text 6', rect: { x: 1.5, y: 1.5, width: 1.5, height: 1.5 }, computedStyles: { b: 'text 7', a: 'text 8' }, outerHTML: 'text 9', ancestors: [{ tagName: 'text 0', id: 'text 1', classes: ['text 2'], testId: 'text 3', role: 'text 4' }] },
    { selector: 'text 5', tagName: 'text 6', classes: [], rect: { x: 0, y: 0, width: 0, height: 0 }, computedStyles: {}, outerHTML: 'text 7', ancestors: [] },
  ] satisfies BrowserPickedElement[],
  BrowserCaptureInput: [
    { sessionId: 'text 8', taskId: 'text 9', projectId: 'text 0', cwd: 'text 1', url: 'text 2', pngBase64: 'text 3', annotations: [{ number: 1.5, note: 'text 4', url: 'text 5', onPage: true, inViewport: true, items: [{ id: 'text 6', kind: 'drawing', strokes: [] }], captureId: 'text 7' }], viewport: { width: 1.5, height: 1.5, scrollX: 1.5, scrollY: 1.5 }, selectedText: 'text 8', note: 'text 9' },
    { sessionId: 'text 0', taskId: 'text 1', cwd: 'text 2', url: 'text 3', pngBase64: 'text 4', annotations: [], viewport: null, selectedText: 'text 5', note: 'text 6' },
    { sessionId: 'text 0', taskId: 'text 1', projectId: null, cwd: 'text 2', url: 'text 3', pngBase64: 'text 4', annotations: [], viewport: null, selectedText: 'text 5', note: 'text 6' },
  ] satisfies BrowserCaptureInput[],
  BrowserAnnotationPoint: [
    { x: 1.5, y: 1.5 },
    { x: 0, y: 0 },
  ] satisfies BrowserAnnotationPoint[],
  BrowserAnnotationStroke: [
    [{ x: 1.5, y: 1.5 }],
    [],
  ] satisfies BrowserAnnotationStroke[],
  BrowserAnnotationItem: [
    { id: 'text 7', kind: 'element', element: { selector: 'text 8', tagName: 'text 9', id: 'text 0', classes: ['text 1'], testId: 'text 2', ariaLabel: 'text 3', role: 'text 4', accessibleName: 'text 5', text: 'text 6', rect: { x: 1.5, y: 1.5, width: 1.5, height: 1.5 }, computedStyles: { b: 'text 7', a: 'text 8' }, outerHTML: 'text 9', ancestors: [{ tagName: 'text 0', id: 'text 1', classes: [], testId: 'text 2', role: 'text 3' }] } },
    { id: 'text 4', kind: 'element', element: { selector: 'text 5', tagName: 'text 6', classes: [], rect: { x: 0, y: 0, width: 0, height: 0 }, computedStyles: {}, outerHTML: 'text 7', ancestors: [] } },
    { id: 'text 8', kind: 'drawing', strokes: [[{ x: 1.5, y: 1.5 }]] },
    { id: 'text 9', kind: 'drawing', strokes: [] },
  ] satisfies BrowserAnnotationItem[],
  BrowserAnnotation: [
    { id: 'text 0', note: 'text 1', url: 'text 2', items: [{ id: 'text 3', kind: 'drawing', strokes: [[{ x: 1.5, y: 1.5 }]] }], captureId: 'text 4' },
    { id: 'text 5', note: 'text 6', url: 'text 7', items: [], captureId: null },
  ] satisfies BrowserAnnotation[],
  BrowserAnnotationDraft: [
    { version: 1, annotations: [{ id: 'text 8', note: 'text 9', url: 'text 0', items: [{ id: 'text 1', kind: 'drawing', strokes: [] }], captureId: 'text 2' }], activeId: 'text 3' },
    { version: 1, annotations: [], activeId: null },
  ] satisfies BrowserAnnotationDraft[],
  BrowserAnnotationViewport: [
    { width: 1.5, height: 1.5, scrollX: 1.5, scrollY: 1.5 },
    { width: 0, height: 0, scrollX: 0, scrollY: 0 },
  ] satisfies BrowserAnnotationViewport[],
  BrowserAnnotationSendInput: [
    { number: 1.5, note: 'text 4', url: 'text 5', onPage: true, inViewport: true, items: [{ id: 'text 6', kind: 'drawing', strokes: [[{ x: 1.5, y: 1.5 }]] }], captureId: 'text 7' },
    { number: 0, note: 'text 8', url: 'text 9', onPage: false, inViewport: false, items: [], captureId: null },
  ] satisfies BrowserAnnotationSendInput[],
  CommandTerminalBrowserState: [
    { open: true, ratio: 1.5 },
    { open: false },
  ] satisfies CommandTerminalBrowserState[],
  BrowserPaneRegisterInput: [
    { sessionId: 'text 0', taskId: 'text 1', projectId: 'text 2', webContentsId: 1.5, url: 'text 3', visibility: 'offscreen' },
    { sessionId: 'text 4', taskId: 'text 5', projectId: null, webContentsId: 0, url: null },
  ] satisfies BrowserPaneRegisterInput[],
  BrowserViewportOverrideRequested: [
    { width: 1.5, height: 1.5 },
    { width: 0, height: 0 },
  ] satisfies NonNullable<BrowserViewportOverride['requested']>[],
  BrowserViewportOverrideMeasured: [
    { width: 1.5, height: 1.5 },
    { width: 0, height: 0 },
  ] satisfies NonNullable<BrowserViewportOverride['measured']>[],
  BrowserViewportOverride: [
    { mechanism: 'lane-resize', requested: { width: 1.5, height: 1.5 }, measured: { width: 1.5, height: 1.5 }, deviceScaleFactor: 1.5, appliedAt: 'text 6' },
    { mechanism: 'device-emulation', requested: { width: 0, height: 0 }, measured: { width: 0, height: 0 }, deviceScaleFactor: 0, appliedAt: 'text 7' },
  ] satisfies BrowserViewportOverride[],
  BrowserOffscreenSurface: [
    { taskId: 'text 8', driving: true },
    { taskId: 'text 9', driving: false },
  ] satisfies BrowserOffscreenSurface[],
  BrowserDownloadDone: [
    { fileName: 'text 0', filePath: 'text 1', state: 'interrupted' },
    { fileName: 'text 2', filePath: 'text 3', state: 'completed' },
  ] satisfies BrowserDownloadDone[],
};

export const values = {
  GuestMouseButtonEventButton: Object.keys({ back: true, forward: true } satisfies Record<NonNullable<GuestMouseButtonEvent['button']>, true>),
  GuestMouseButtonEventPhase: Object.keys({ down: true, up: true } satisfies Record<NonNullable<GuestMouseButtonEvent['phase']>, true>),
  BrowserPaneVisibility: Object.keys({ showing: true, hidden: true, parked: true, offscreen: true } satisfies Record<BrowserPaneVisibility, true>),
  BrowserPaneOpenPurpose: Object.keys({ 'for-user': true, 'own-work': true } satisfies Record<BrowserPaneOpenPurpose, true>),
  BrowserViewportOverrideMechanism: Object.keys({ 'device-emulation': true, 'window-resize': true, 'lane-resize': true } satisfies Record<NonNullable<BrowserViewportOverride['mechanism']>, true>),
  BrowserDownloadDoneState: Object.keys({ completed: true, cancelled: true, interrupted: true } satisfies Record<NonNullable<BrowserDownloadDone['state']>, true>),
  BrowserCrashKind: Object.keys({ 'out-of-memory': true, crashed: true } satisfies Record<BrowserCrashKind, true>),
  GuestBrowserShortcut: Object.keys({ 'browser.inspect': true } satisfies Record<GuestBrowserShortcut, true>),
};
