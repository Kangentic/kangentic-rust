/** Which cards show for a search, priorities and labels. Most inputs come from a fixed seed. */
import { boardTaskFilter, isOpenFilter, matchesBoardTaskFilter, type FilterableTask } from '../../../../../../src/renderer/utils/board-task-filter';
import { seeded } from '../../../../utils/board/fixtures/record/helpers';

const next = seeded(4242);
const pick = <Value>(values: readonly Value[]) => values[next(values.length)];
const some = <Value>(values: readonly Value[]) => values.filter(() => next(3) === 0);

const queries = ['', '   ', '#', '#1', '#12', ' #12 ', '# 12', '#12a', '12', 'fix', ' FIX the ', 'caf\u00c9', '\u0130stanbul', '\ufeffboard\u00a0', 'nothing has this', '#0', 'a'];
const titles = ['Fix the board', 'fix', 'Caf\u00e9 menu', 'i\u0307stanbul trip', 'Board filters', 'A', '\u03a3\u0391\u03a3', ''];
const filterCase = () => {
  const card = { priority: next(4), labels: some(['ui', 'bug', 'UI']), title: pick(titles), description: pick([...titles, 'see #12']), display_id: pick([null, 0, 1, 2, 12, 123, 120, 21]) };
  return [card, pick(queries), next(3) === 0 ? some([0, 1, 2, 3]) : [], next(3) === 0 ? some(['ui', 'bug', 'none']) : []] as [FilterableTask, string, number[], string[]];
};

export const taskFilter = {
  'board-task-filter': {
    call: (record: FilterableTask, query: string, priorities: number[], labels: string[]) => {
      const filter = boardTaskFilter(query, new Set(priorities), new Set(labels));
      return { search: filter.normalizedSearch, digits: filter.ticketDigits, open: isOpenFilter(filter), matches: matchesBoardTaskFilter(record, filter) };
    },
    inputs: Array.from({ length: 500 }, filterCase),
  },
};
