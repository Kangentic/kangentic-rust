// What the components draw first, and what the plain functions beside them answer. What a click and a key do is
// compared in the browser: examples/original draws the originals, examples/pages the port.
import { addProjectChoice, choiceInputs, remoteInputs, remoteProject } from './record/add-project';
import { branchMenu, branchPicker, branchRow, howItRuns, menuInputs, pickerInputs, rowInputs, runInputs } from './record/branch';
import { markup, names } from './record/markup';
import { field, fieldNames, fontMenu, modelMenu, optionMenu } from './record/menus';
import { attached, attachedInputs, closing, closingInputs, newTask, newTaskInputs, moved, movedInputs, offered, offeredInputs, submitted, submittedInputs } from './record/new-task';
import { breadcrumbOf, chooseFolder, matchingFolders, splitTypedDirectory } from '../../../../../../src/renderer/components/dialogs/remote-directory';
import { runSettingsFrom, showsPlannedTaskRows } from '../../../../../../src/renderer/components/dialogs/workflow-task-form';

const folders = ['src', 'Sites', 'site-two', '.config', 'Été', 'İstanbul', '日本'].map((name, index) => ({ name, isGitRepo: index % 2 === 0 }));

export default {
  markup: {
    call: markup,
    inputs: names.map((name): [string] => [name]),
    // Ten minutes after the reports.
    now: '2026-11-02T09:10:00.000Z',
  },
  'field-markup': { call: field, inputs: fieldNames.map((name): [string] => [name]) },
  'option-menu': {
    call: optionMenu,
    inputs: [['', '', 'combobox'], ['zh-cn', '', 'combobox'], ['en', 'CN', ''], ['', 'ish', 'agent'], ['', '"q', 'agent'], ['en', ' ', 'agent'], ['en', 'none', 'agent'], ['en', 'PT-', 'agent'], ['en', 'brasil', 'agent'], ['en', '<b>x</b>', 'agent']] as [string, string, string][],
  },
  'font-menu': {
    call: fontMenu,
    inputs: [['', ''], ['Courier New', ''], ['Con', 'Con'], ['x', 'MONO'], ['x', 'no "such" font'], ['x', '<b>x</b>']] as [string, string][],
  },
  'model-menu': {
    call: modelMenu,
    inputs: ['', 'opus', 'claude-opus-5-5', 'claude-opus-5-5[1m]', 'claude-sonnet-5', 'claude-sonnet-5[1m]', 'claude-haiku-4-5-20250901', 'gemini-2.5-pro[1m]', 'unknown-1']
      .flatMap((value) => [[value, '', false, true], [value, '', true, true], [value, '', false, false], [value, '', true, false]] as [string, string, boolean, boolean][])
      .concat(['OPUS', 'Sonnet 5.5', 'sonnet 5', '20250901', '2025', 'haiku', 'gemini', 'best', 'claude ', 'no "such"', '[1m]', '<b>x</b>'].flatMap((typed) => [[typed, typed, false, true], ['claude-sonnet-5', typed, false, false], ['', typed, true, true]] as [string, string, boolean, boolean][]))
      .concat([['claude-haiku-4-5-20250901', '', true, true, ['claude-haiku-5']]] as never),
  },
  'branch-picker': { call: branchPicker, inputs: pickerInputs },
  'branch-menu': { call: branchMenu, inputs: menuInputs },
  'branch-row': { call: branchRow, inputs: rowInputs },
  'how-it-runs': { call: howItRuns, inputs: runInputs },
  'add-project-choice': { call: addProjectChoice, inputs: choiceInputs },
  'remote-project': { call: remoteProject, inputs: remoteInputs },
  'new-task': { call: newTask, inputs: newTaskInputs },
  'new-task-closing': { call: closing, inputs: closingInputs },
  'new-task-submitted': { call: submitted, inputs: submittedInputs },
  'new-task-moved': { call: moved, inputs: movedInputs },
  'new-task-attached': { call: attached, inputs: attachedInputs },
  'new-task-projects': { call: offered, inputs: offeredInputs },
  'split-typed-directory': {
    call: splitTypedDirectory,
    inputs: ['', '  ', '~', ' ~ ', '~/', 'src', ' src ', '~/src', '~/src/', '~/src/app', '/', '/srv', '/srv//www', 'a/b', '~x', '\u{feff}~/été/日本', '~/a b/c d', 'C:\\work'].map((text): [string] => [text]),
  },
  'matching-folders': {
    call: matchingFolders,
    inputs: ['', 's', 'S', 'SITE', 'sites', '.', 'é', 'É', 'i', 'İ', '日', 'zzz', ' s'].map((tail): [typeof folders, string] => [folders, tail]),
  },
  'choose-folder': {
    call: chooseFolder,
    inputs: [['~/', folders[0]], ['/srv/', folders[4]], ['', folders[6]]] as [string, typeof folders[0]][],
  },
  breadcrumb: {
    call: breadcrumbOf,
    inputs: [
      ['/home/dev', '/home/dev'], ['/home/dev', '/home/dev/'], ['/home/dev/', '/home/dev'], ['/home/dev/src/app', '/home/dev'], ['/home/dev/src//app/', '/home/dev///'],
      ['/home/developer', '/home/dev'], ['/srv/www', '/home/dev'], ['/srv/www', '/'], ['/', '/'], ['', ''], ['/été/日本', '/été'],
    ] as [string, string][],
  },
  'run-settings': {
    call: runSettingsFrom,
    inputs: [[undefined], [{
      base_branch: 'dev', use_worktree: 0, run_mode: 'agent_override', profile_id: 'p', agent_override: 'claude', model_override: 'opus', effort_override: 'high', permission_mode: 'plan',
    }], [{
      base_branch: '', use_worktree: 1, run_mode: 'column_settings', profile_id: null, agent_override: '', model_override: null, effort_override: null, permission_mode: null,
    }]] as unknown as Parameters<typeof runSettingsFrom>[],
  },
  'planned-task-rows': {
    call: (workflowMode: boolean, cardId: string | null) => [showsPlannedTaskRows(workflowMode, undefined), showsPlannedTaskRows(workflowMode, { existing_task_id: cardId })],
    inputs: [[true, null], [true, ''], [true, 't'], [false, null], [false, 't']] as [boolean, string | null][],
  },
};
