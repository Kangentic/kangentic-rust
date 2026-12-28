import type { CustomSoundPick, NotificationInput, SelectFileOptions, SelectFolderOptions } from '../../../../../src/shared/types';

export const samples = {
  SelectFolderOptions: [
    { title: 'text 0', buttonLabel: 'text 1', message: 'text 2', defaultPath: 'text 3' },
    {  },
  ] satisfies SelectFolderOptions[],
  SelectFileOptions: [
    { title: 'text 4', defaultPath: 'text 5', buttonLabel: 'text 6' },
    {  },
  ] satisfies SelectFileOptions[],
  NotificationInput: [
    { title: 'text 7', body: 'text 8', projectId: 'text 9', taskId: 'text 0', event: 'onSpawnStalled' },
    { title: 'text 1', body: 'text 2', projectId: 'text 3', taskId: 'text 4' },
  ] satisfies NotificationInput[],
  CustomSoundPick: [
    { status: 'picked', fileName: 'text 5' },
    { status: 'picked', fileName: 'text 6' },
    { status: 'cancelled' },
    { status: 'refused', reason: 'text 7' },
    { status: 'refused', reason: 'text 8' },
  ] satisfies CustomSoundPick[],
};

export const values = {

};
