import { given, useAnswers } from '../../answers';

const toggle = () => useAnswers.setState((state) => ({ sidebar: { ...state.sidebar, open: !state.sidebar.open } }));
export const useSidebarResize = (saved: typeof given.sidebar) => {
  given.sidebar = saved;
  return { ...useAnswers((state) => state.sidebar), toggle, onResizeStart: () => {} };
};
