import { useAnswers } from '../../answers';

const open = () => useAnswers.setState({ searchOpen: true });
const close = () => useAnswers.setState({ searchOpen: false });
export const useSearchPalette = () => ({ isOpen: useAnswers((state) => state.searchOpen), open, close });
