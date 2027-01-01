/** Dragging the rows of the backlog. */
import { play, type Step } from '../../../../hooks/fixtures/record/page';
import { mount } from '../../../../hooks/fixtures/record/hooks';
import { computeSlotReorder, useBacklogDragDrop } from '../../../../../../src/renderer/hooks/useBacklogDragDrop';
import { useBacklogStore } from '../../../../../../src/renderer/stores/backlog-store';
import type { BacklogTask } from '../../../../../../src/shared/types';

const rows = (ids: string[]) => ids.map((id) => ({ id }));
interface BacklogStart { display: string[]; all: string[] }
const playBacklog = (start: BacklogStart, steps: Step[]) => play(steps.flatMap((step): Step[] => [step, ['look']]), ({ note }) => {
  useBacklogStore.setState({ reorderItems: (ids: string[], moved: string) => note('order', ids, moved) } as never);
  let props = start;
  const mounted = mount(({ display, all }: BacklogStart) => useBacklogDragDrop(rows(display) as BacklogTask[], rows(all) as BacklogTask[]), props);
  const event = (active: string, over: string | null) => ({ active: { id: active }, over: over === null ? null : { id: over } }) as never;
  return {
    start: (id: string) => mounted.result().handleDragStart(event(id, null)),
    end: (active: string, over: string | null) => mounted.result().handleDragEnd(event(active, over)),
    cancel: () => mounted.result().handleDragCancel(),
    rows: (display: string[], all: string[]) => { props = { display, all }; mounted.update(props); },
    look: () => note('drags', mounted.result().activeId, mounted.result().activeItem?.id ?? null),
  };
});
const letters = (text: string) => text.split('');

export const rowDrag = {
  'slot-reorder': {
    call: (order: string[], all: string[]) => computeSlotReorder(rows(order), rows(order), rows(all)),
    inputs: [['bca', 'abc'], ['ba', 'ab'], ['abc', 'abc'], ['dbe', 'abcde'], ['cb', 'abcd'], ['b', 'abc'], ['ca', 'abc'], ['fa', 'abcdef'], ['cba', 'abc'], ['eca', 'abcde'], ['', ''], ['', 'abc'], ['a', 'a'], ['gone', 'ab']]
      .map((pair) => pair.map(letters)),
  },
  'backlog-drag': {
    call: playBacklog,
    inputs: ([
      [{ display: ['a', 'b', 'c'], all: ['a', 'b', 'c'] }, [['start', 'a'], ['end', 'a', 'c'], ['start', 'c'], ['end', 'c', 'a']]],
      [{ display: ['d', 'b'], all: ['a', 'b', 'c', 'd'] }, [['start', 'd'], ['end', 'd', 'b']]],
      [{ display: ['a', 'b'], all: ['a', 'b'] }, [['start', 'a'], ['end', 'a', null], ['start', 'a'], ['end', 'a', 'a'], ['start', 'a'], ['cancel'], ['end', 'a', 'gone'], ['end', 'gone', 'a']]],
      [{ display: ['a', 'b'], all: ['a', 'b'] }, [['start', 'a'], ['rows', ['b'], ['b']], ['end', 'a', 'b'], ['start', 'gone'], ['cancel']]],
    ] as Array<[BacklogStart, Step[]]>),
  },
};
