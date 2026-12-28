// In place of a task's window, which another crate has: it says what it was given, and has a button for each thing its
// host does. `examples/pages/task_window.rs` is the same for the port.
import { useEffect, type PointerEvent } from 'react';
import { useTaskDetailHost } from '../../../../../../../../../../src/renderer/components/dialogs/task-detail/task-detail-host';
import { registerWindowCloser, unregisterWindowCloser } from '../../../../../../../../../../src/renderer/window-manager/store/window-close-registry';
import type { Task } from '../../../../../../../../../../src/shared/types';
import { play } from '../../hooks/useTerminal';

interface TaskDetailWindowProps {
  task: Task;
  windowId: string;
  isFocused: boolean;
  isMaximized: boolean;
  initialEdit?: boolean;
  titleBarPointerDown: (event: PointerEvent) => void;
  requestClose: () => void;
}

export function TaskDetailWindow({ task, windowId, isFocused, isMaximized, initialEdit, titleBarPointerDown, requestClose }: TaskDetailWindowProps) {
  const host = useTaskDetailHost();
  useEffect(() => {
    registerWindowCloser(windowId, requestClose);
    return () => unregisterWindowCloser(windowId);
  }, [windowId, requestClose]);
  useEffect(() => {
    if (!isFocused || host.shortcutsSuppressed) return;
    const close = (event: KeyboardEvent) => { if (event.key === 'Escape') requestClose(); };
    document.addEventListener('keydown', close);
    return () => document.removeEventListener('keydown', close);
  }, [isFocused, host.shortcutsSuppressed, requestClose]);
  const writes: Record<string, () => Promise<unknown>> = {
    update: () => host.updateTask({ id: task.id, title: 'Renamed' }),
    delete: () => host.deleteTask(task.id),
    move: () => host.moveTask({ taskId: task.id, targetSwimlaneId: 'lane-review', targetPosition: 0 }),
    unarchive: () => host.unarchiveTask({ id: task.id, targetSwimlaneId: 'lane-review' }),
    backlog: () => host.sendToBacklog(task.id),
    refresh: () => host.refresh(),
  };
  const write = (name: string) => {
    writes[name]().then(() => play()?.hear('host', name, 'done'), (error: Error) => play()?.hear('host', name, error.message));
  };
  const given = [windowId, isFocused, isMaximized, Boolean(initialEdit), host.shortcutsSuppressed, host.projectId, host.swimlanes.length];
  return (
    <div data-testid="task-detail-dialog" data-detail-task-id={task.id} style={{ height: '100%' }}>
      <div data-testid="task-detail-titlebar" style={{ height: '32px' }} onPointerDown={titleBarPointerDown}>{task.title}</div>
      <p data-testid="task-detail-given">{JSON.stringify(given)}</p>
      {Object.keys(writes).map((name) => <button key={name} data-testid={`host-${name}`} onClick={() => write(name)}>{name}</button>)}
      <button data-testid="task-detail-close" onClick={() => requestClose()}>Close</button>
    </div>
  );
}
