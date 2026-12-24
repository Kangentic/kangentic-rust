import { useAnswers } from '../../answers';

const toggle = () => useAnswers.setState((state) => ({ sidebar: { ...state.sidebar, open: !state.sidebar.open } }));
export const useSidebarResize = () => ({ ...useAnswers((state) => state.sidebar), toggle, onResizeStart: () => {} });
