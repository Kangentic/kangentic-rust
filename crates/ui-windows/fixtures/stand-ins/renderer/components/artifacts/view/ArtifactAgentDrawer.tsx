// Of another crate. A scene says whether a drawer can have the terminal of the task's agent.
export const useDrawerMayHoldTaskSession = () => (globalThis as { portDrawer?: boolean }).portDrawer ?? false;
