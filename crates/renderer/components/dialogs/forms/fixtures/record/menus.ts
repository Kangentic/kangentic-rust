// What the menus of the fields hold for a typed text.
import { drawn } from '../../../../../../../scripts/port-record-page';
import React from 'react';
import type { ReactElement } from 'react';
import { Combobox } from '../../../../../../../src/renderer/components/dialogs/Combobox';
import { FontCombobox } from '../../../../../../../src/renderer/components/dialogs/FontCombobox';
import { ModelCombobox } from '../../../../../../../src/renderer/components/dialogs/ModelCombobox';
import { pieces } from './pieces';

const nothing = () => {};

/** Draws a component whose first states are these, in the order it asks for them. */
export function opened<Props extends object>(component: (props: Props) => ReactElement, states: unknown[], props: Props): string {
  const Opened = () => {
    const { useState } = React;
    const given = [...states];
    React.useState = ((first: unknown) => useState(given.length > 0 ? given.shift() : first)) as typeof useState;
    try {
      return component(props);
    } finally {
      React.useState = useState;
    }
  };
  return drawn(React.createElement(Opened));
}

/** What is in the menu, without the popover around it, which another crate draws. */
function menuOf(html: string): string[] {
  const inside = html.slice(html.indexOf('>', html.indexOf('role="listbox"')) + 1);
  return pieces(inside.slice(0, inside.lastIndexOf('</div></div>')));
}

const languages = [
  { value: 'en', label: 'English' },
  { value: 'zh-cn', label: 'Chinese', detail: '(zh-cn)' },
  { value: 'x', label: 'Plain "quoted" <one>', detail: '' },
  { value: 'pt-br', label: 'Portuguese', detail: 'Brasil' },
];
export const optionMenu = (value: string, typed: string, testId: string) =>
  menuOf(opened(Combobox, [true, typed], { value, options: languages, onChange: nothing, testId }));

const fonts = ['Consolas', 'Courier New', 'JetBrains Mono'];
export const fontMenu = (value: string, typed: string) =>
  menuOf(opened(FontCombobox, [true, typed], { value, fonts, onChange: nothing }));

const models = [
  'claude-opus-5-5', 'claude-opus-5-5[1m]', 'claude-sonnet-5-5', 'claude-sonnet-5', 'claude-sonnet-5[1m]',
  'claude-haiku-4-5', 'claude-haiku-4-5-20251001', 'claude-haiku-4-5-20250901', 'gemini-2.5-pro[1m]', 'opus',
];
const modelDisplayNames = {
  'claude-opus-5-5': 'Opus 5.5', 'claude-sonnet-5-5': 'Sonnet 5.5', 'claude-sonnet-5': 'Sonnet 5',
  'claude-haiku-4-5-20251001': 'Haiku 4.5', opus: 'Opus', sonnet: 'Sonnet',
};
const contextWindows = { 'claude-sonnet-5-5': 200000, 'claude-haiku-4-5': 1000000, 'claude-opus-5-5': 200000 };
const modelAliases = [{ id: 'opus', resolvesTo: 'claude-opus-5-5' }, { id: 'sonnet', resolvesTo: 'claude-sonnet-5-5' }, { id: 'best' }];
export const modelMenu = (value: string, typed: string, isExpanded: boolean, hasAliases: boolean, more: string[] = []) =>
  menuOf(opened(ModelCombobox, [true, typed, isExpanded], {
    value, availableModels: [...models, ...more], modelDisplayNames, contextWindows, modelAliases: hasAliases ? modelAliases : [], onChange: nothing,
  }));

/** The fields with their menu shut. */
const fields: Record<string, ReactElement> = {
  options: React.createElement(Combobox, { value: '', onChange: nothing, options: languages }),
  'options value': React.createElement(Combobox, { value: 'zh-cn', onChange: nothing, options: languages, className: 'flex-1', testId: 'language' }),
  'options unknown value': React.createElement(Combobox, { value: 'gone', onChange: nothing, options: languages, allowClear: false }),
  'options disabled': React.createElement(Combobox, { value: 'en', onChange: nothing, options: languages, disabled: true, placeholder: 'Off' }),
  'options muted icon': React.createElement(Combobox, {
    value: '', onChange: nothing, options: languages, placeholder: 'Agent default', placeholderVariant: 'muted', leadingIcon: React.createElement('b', null, 'icon'),
  }),
  'options none': React.createElement(Combobox, { value: '', onChange: nothing, options: [] }),
  fonts: React.createElement(FontCombobox, { value: 'Consolas', onChange: nothing, fonts, className: 'w-64' }),
  'fonts none': React.createElement(FontCombobox, { value: '', onChange: nothing, fonts: [] }),
  models: React.createElement(ModelCombobox, { value: '', onChange: nothing, availableModels: models }),
  'models alias': React.createElement(ModelCombobox, {
    value: 'opus', onChange: nothing, availableModels: models, modelAliases, modelDisplayNames, className: 'w-full', testId: 'model',
  }),
  'models unknown value': React.createElement(ModelCombobox, { value: 'claude-haiku-4-5-20251001', onChange: nothing, availableModels: [], modelDisplayNames }),
  'models none': React.createElement(ModelCombobox, { value: '', onChange: nothing, availableModels: [], placeholder: 'Agent default', placeholderVariant: 'muted' }),
};
export const fieldNames = Object.keys(fields);
export const field = (name: string) => pieces(drawn(fields[name]));
