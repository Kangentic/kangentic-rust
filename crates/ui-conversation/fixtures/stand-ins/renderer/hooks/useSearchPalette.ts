import { given, useAnswers } from '../../answers';

const open = () => useAnswers.setState({ searchOpen: true });
const close = () => useAnswers.setState({ searchOpen: false });
export const useSearchPalette = ({ onPlainFindKey }: { onPlainFindKey: () => boolean }) => {
  given.onPlainFindKey = onPlainFindKey;
  return { isOpen: useAnswers((state) => state.searchOpen), open, close };
};
